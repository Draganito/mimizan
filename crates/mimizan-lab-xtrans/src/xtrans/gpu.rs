//! The first step's priors on the graphics card.
//!
//! What [`separate_bank_watched`](super::separate_bank_watched) does on
//! the processor, with the same tiles, the same systems and the same sums,
//! in single precision: Metal on macOS, DirectX 12 on Windows, Vulkan on
//! Linux, one set of shaders for the three.
//!
//! The processor keeps what needs its precision and costs little: the
//! mosaic's spectra, and the factor of every set's system under each
//! prior ([`Ready`]), while the card works through the prior before. The
//! card solves every set with that factor (`solve.wgsl`), transforms the
//! estimates back (`fft.wgsl`, its sums written out by [`kernel`]),
//! gathers the evidence around every pixel (`energy.wgsl`, and its
//! window along the columns in `columns.wgsl`) and, with the window
//! along the rows, adds the prior to the pixel's running sums
//! (`weigh.wgsl`). The sums come back after the last prior.
//!
//! Four tiles go through at a time, a tile to a lane of a `vec4`. No
//! buffer is larger than WebGPU's least limits allow, so a card is not
//! asked for more than every card has to give; and it is not asked to
//! hold more than [`HELD`] at once, a frame that needs more going
//! through in parts ([`run`]).
//!
//! A set's system falls into blocks of bins ([`Blocks`]), and the card
//! solves each block by itself, as the processor does.
//!
//! Anything the card refuses is an `Err`, and so is a card that does not
//! come back in time ([`PATIENT`]) or gives back what are not numbers.
//! So is a card that would take longer than the processor, whose pace
//! is measured for it ([`bank_pace`], [`too_slow`]), and a card whose
//! numbers are not the processor's on the one tile the processor works
//! out as well ([`NEAR`]). The caller then separates on the processor:
//! the picture does not depend on the card being there. A card that
//! was left is not asked again for a while ([`at_hand`]).

mod kernel;

use super::{bank_pace, spectra, up6, Blocks, ByPlanes, Prior, Ready, Selection, Weigher, XParams, XTile};
use crate::filter::{gaussian_kernel, reflect};
use crate::plane::Plane;
use kernel::Kernel;
use rayon::prelude::*;
use std::collections::HashMap;
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

/// Tiles that go through the card together.
const LANES: usize = 4;

/// Planes the transform back runs over for [`LANES`] tiles: `Ĉ1 + i·Ĉ2`
/// of each, and `G⁻¹m` of two tiles in one, both being real pictures.
const PLANES: usize = 6;

/// The largest radix of one stage of the transform. Every stage reads
/// and writes every plane once, and on a card that is what a stage costs:
/// its sums, written out ([`Kernel`]), are little beside it. A tile of
/// 1056 is 33·32, two stages along each axis; measured on an integrated
/// Radeon, three stages of up to 16 took a third longer and stages of up
/// to 96 no less.
const RADIX_TOP: usize = 33;

/// How long the card is waited for before the processor takes over,
/// as long as nothing is known of its pace.
const PATIENCE: Duration = Duration::from_secs(120);

/// Once the card has been through a prior: how many times the longest
/// it took for one it is waited for, and the least it is given. A card
/// that stops answering is then left after seconds and not after
/// minutes.
const PATIENT: f64 = 20.0;
const LEAST: Duration = Duration::from_secs(10);

/// What the card is asked to hold at once, in bytes, at the most: what
/// a card of 2 GB has left beside a desktop. A frame of 26 MP is 1.1 GB
/// and goes in whole; a larger one goes in parts ([`run`]).
const HELD: u64 = 1200 << 20;

/// The card is left when what it still has to do would take this many
/// times what the processor takes for the whole of it ([`too_slow`]).
/// Not 1: both times are measured, and a card that is as fast as the
/// processor should not be taken one time and left the next.
const SLOWER: f64 = 1.1;

/// How long a card that was left is not asked again: what made it
/// slower or made it fail, a desktop that has its memory or a machine
/// that holds it back, lasts longer than a file, and every file that
/// asks it anew pays for it.
const REST: Duration = Duration::from_secs(600);

/// The processor's tile goes through every prior where the processor
/// waited for the card this many times as long as a prior on its tile
/// took it: there the tile costs nothing. A card that does not let the
/// processor wait is held up by the tile, and is held against it after
/// two priors only.
const FREE: f64 = 2.0;

/// How far the card's chrominances may lie from the processor's on the
/// tile both work out ([`run`]), in units of the mosaic. Single
/// precision left them 10⁻⁶ apart at the most on the tile of six
/// cameras' frames, from ISO 200 to ISO 51200 and of 24, 26 and 40 MP,
/// and 4·10⁻⁶ anywhere on the tests' mosaics; a lane taken for another
/// is 10⁻² and more.
const NEAR: f64 = 1e-4;

#[cfg(test)]
thread_local! {
    /// Waits a test lets the card answer before it stops answering.
    static ANSWERS: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
    /// What a test has the card's chrominances be off by.
    static SPOILT: std::cell::Cell<f64> = const { std::cell::Cell::new(0.0) };
    /// A test has the processor be without the time for its tile.
    static HURRIED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// For a test elsewhere: the card stops answering after `answers` waits
/// in this thread, or answers again, and no card counts as left.
#[cfg(test)]
pub(crate) fn stops_after(answers: Option<usize>) {
    ANSWERS.set(answers);
    *LEFT.lock().unwrap_or_else(|p| p.into_inner()) = None;
}

/// Why a card did not do the work.
#[derive(Debug)]
enum Why {
    /// It could not.
    Failed(String),
    /// It would have taken longer than the processor.
    Slower(String),
    /// It gave back what is not the picture.
    Wrong(String),
}

impl From<String> for Why {
    fn from(e: String) -> Why {
        Why::Failed(e)
    }
}

impl Why {
    fn said(self) -> String {
        match self {
            Why::Failed(e) | Why::Slower(e) | Why::Wrong(e) => e,
        }
    }

    /// The card left for this, as of now ([`LEFT`]).
    fn left(&self) -> Left {
        let (was, lasts) = match self {
            Why::Failed(_) => ("it failed", Some(REST)),
            Why::Slower(_) => ("it was slower than the processor", Some(REST)),
            // What computes something else once does so again.
            Why::Wrong(_) => ("its picture was not the processor's", None),
        };
        Left { at: Instant::now(), was, lasts }
    }
}

/// A card that was left: when, what is said of it, and how long it is
/// not asked again; without an end, not as long as the program runs.
#[derive(Clone, Copy, Debug)]
struct Left {
    at: Instant,
    was: &'static str,
    lasts: Option<Duration>,
}

impl Left {
    /// What is said of the card at `now`, while it is still not to be
    /// asked.
    fn still(&self, now: Instant) -> Option<String> {
        let ago = now.saturating_duration_since(self.at);
        match self.lasts {
            None => Some(self.was.to_string()),
            Some(lasts) => (ago < lasts).then(|| format!("{} {} s ago", self.was, ago.as_secs())),
        }
    }
}

/// The card that was left last, if one was.
static LEFT: Mutex<Option<Left>> = Mutex::new(None);

/// A graphics card made ready: its queue and the programs it has been
/// given so far.
pub struct Card {
    device: wgpu::Device,
    queue: wgpu::Queue,
    name: String,
    /// The programs compiled, by their text: the next file's are the
    /// same, and a card's compiler takes its time.
    programs: Mutex<HashMap<String, wgpu::ComputePipeline>>,
    /// The first thing the card refused since it was last asked.
    refused: Arc<Mutex<Option<String>>>,
}

impl Card {
    /// The system's graphics card. `software` takes a renderer that runs
    /// on the processor as well, which is slower than this program's own
    /// arithmetic and is for testing the shaders where no card is.
    pub fn open(software: bool) -> Result<Card, String> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::PRIMARY,
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        });
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            ..Default::default()
        }))
        .map_err(|e| format!("no graphics card: {e}"))?;
        let info = adapter.get_info();
        if info.device_type == wgpu::DeviceType::Cpu && !software {
            return Err(format!("{} runs on the processor", info.name));
        }
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("mimizan x-trans"),
            memory_hints: wgpu::MemoryHints::Performance,
            ..Default::default()
        }))
        .map_err(|e| format!("{}: {e}", info.name))?;
        let refused = Arc::new(Mutex::new(None));
        let note = Arc::clone(&refused);
        device.on_uncaptured_error(Arc::new(move |e: wgpu::Error| {
            let mut first = note.lock().unwrap_or_else(|p| p.into_inner());
            first.get_or_insert_with(|| e.to_string());
        }));
        let card = Card {
            name: format!("{} ({})", info.name, info.backend),
            programs: Mutex::new(HashMap::new()),
            device,
            queue,
            refused,
        };
        card.wait(None, PATIENCE)?;
        Ok(card)
    }

    /// The card's name and the interface it is spoken to through.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// What the card refused, if it refused anything.
    fn asked(&self) -> Result<(), String> {
        match self.refused.lock().unwrap_or_else(|p| p.into_inner()).take() {
            Some(e) => Err(format!("{}: {e}", self.name)),
            None => Ok(()),
        }
    }

    /// Wait until the card is through `index`, or through all it was
    /// given, and no longer than `patience`.
    fn wait(&self, index: Option<wgpu::SubmissionIndex>, patience: Duration) -> Result<(), String> {
        #[cfg(test)]
        match ANSWERS.get() {
            Some(0) => return Err(format!("{}: a test stopped it", self.name)),
            Some(left) => ANSWERS.set(Some(left - 1)),
            None => {}
        }
        self.device
            .poll(wgpu::PollType::Wait { submission_index: index, timeout: Some(patience) })
            .map_err(|e| format!("{}: {e}", self.name))?;
        self.asked()
    }

    fn room(&self, label: &'static str, bytes: u64, usage: wgpu::BufferUsages) -> wgpu::Buffer {
        self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size: bytes,
            usage,
            mapped_at_creation: false,
        })
    }

    /// A buffer that holds `values` from the start.
    fn holding<T: bytemuck::Pod>(
        &self,
        label: &'static str,
        values: &[T],
        usage: wgpu::BufferUsages,
    ) -> Result<wgpu::Buffer, String> {
        let bytes: &[u8] = bytemuck::cast_slice(values);
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size: bytes.len() as u64,
            usage,
            mapped_at_creation: true,
        });
        self.asked()?;
        buffer
            .slice(..)
            .get_mapped_range_mut()
            .map_err(|e| format!("{}: {e}", self.name))?
            .copy_from_slice(bytes);
        buffer.unmap();
        Ok(buffer)
    }

    /// `source` compiled for the card, once.
    fn program(&self, label: &'static str, source: &str) -> wgpu::ComputePipeline {
        let mut programs = self.programs.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(program) = programs.get(source) {
            return program.clone();
        }
        let module = self.device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some(label),
            source: wgpu::ShaderSource::Wgsl(source.into()),
        });
        let program = self.device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some(label),
            layout: None,
            module: &module,
            entry_point: Some("main"),
            compilation_options: Default::default(),
            cache: None,
        });
        programs.insert(source.to_string(), program.clone());
        program
    }

    /// `buffers` as the bindings 0, 1, 2 … of `program`.
    fn bound(&self, program: &wgpu::ComputePipeline, buffers: &[&wgpu::Buffer]) -> wgpu::BindGroup {
        let entries: Vec<wgpu::BindGroupEntry> = buffers
            .iter()
            .enumerate()
            .map(|(i, b)| wgpu::BindGroupEntry { binding: i as u32, resource: b.as_entire_binding() })
            .collect();
        self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &program.get_bind_group_layout(0),
            entries: &entries,
        })
    }
}

/// One stage of the transform back.
struct Stage {
    /// 0 along a row, 1 along a column.
    axis: usize,
    radix: usize,
    /// Lines of the stage's length side by side in one line of the plane.
    stride: usize,
}

impl Stage {
    /// The stage's program for planes of `tw × th`; `scale` is what the
    /// values it writes are multiplied by.
    fn source(&self, tw: usize, th: usize, scale: f32) -> String {
        let (n, lines) = if self.axis == 0 { (tw, th) } else { (th, tw) };
        let kernel = Kernel::new(self.radix);
        let mut steps: Vec<String> = (0..self.radix)
            .map(|j| format!("let x{j} = src[base + (call + {j}u * CALLS) * ALONG];"))
            .collect();
        steps.extend(kernel.text());
        let turned = self.turns(tw, th);
        for (k, sum) in kernel.sums().into_iter().enumerate() {
            let mut value = sum;
            if turned && k > 0 {
                value = format!("times({value}, roots[FIRST + {k}u * at * S])");
            }
            if scale != 1.0 {
                value = format!("{value} * {scale:?}");
            }
            steps.push(format!("dst[to + {k}u * S * ALONG] = {value};"));
        }
        let steps: Vec<String> = steps.iter().map(|line| format!("    {line}")).collect();
        let number = |v: usize| v.to_string();
        [
            ("{TW}", number(tw)),
            ("{TH}", number(th)),
            ("{PLANES}", number(PLANES)),
            ("{R}", number(self.radix)),
            ("{S}", number(self.stride)),
            ("{CALLS}", number(n / self.radix)),
            ("{LINES}", number(lines)),
            ("{ALONG}", number(if self.axis == 0 { 1 } else { tw })),
            ("{ACROSS}", number(if self.axis == 0 { tw } else { 1 })),
            ("{FIRST}", number(if self.axis == 0 { 0 } else { tw })),
            ("{CALL}", (if self.axis == 0 { "x" } else { "y" }).to_string()),
            ("{LINE}", (if self.axis == 0 { "y" } else { "x" }).to_string()),
            ("{KERNEL}", steps.join("\n")),
        ]
        .iter()
        .fold(include_str!("gpu/fft.wgsl").to_string(), |text, (name, value)| text.replace(name, value))
    }

    /// Whether the stage turns what it writes. The last of an axis does
    /// not: its lines are of length 1, and their root is 1.
    fn turns(&self, tw: usize, th: usize) -> bool {
        (if self.axis == 0 { tw } else { th }) > self.stride * self.radix
    }

    /// The groups of calls that cover planes of `tw × th`.
    fn groups(&self, tw: usize, th: usize) -> (u32, u32) {
        let groups_of = |n: usize| n.div_ceil(8) as u32;
        if self.axis == 0 {
            (groups_of(tw / self.radix), groups_of(th))
        } else {
            (groups_of(tw), groups_of(th / self.radix))
        }
    }
}

/// The card this program works on, opened at the first use and kept.
static CARD: Mutex<Option<Arc<Card>>> = Mutex::new(None);

fn card() -> Result<Arc<Card>, String> {
    let mut kept = CARD.lock().unwrap_or_else(|p| p.into_inner());
    if let Some(card) = &*kept {
        return Ok(Arc::clone(card));
    }
    // The tests take a renderer on the processor as well: a runner has
    // no card.
    let card = std::panic::catch_unwind(|| Card::open(cfg!(test)))
        .unwrap_or_else(|_| Err("the graphics card's driver failed".into()))?;
    let card = Arc::new(card);
    *kept = Some(Arc::clone(&card));
    Ok(card)
}

/// The name of the graphics card the first step can run on, or why it
/// cannot. The card is opened by this and kept.
pub fn available() -> Result<String, String> {
    card().map(|c| c.name.clone())
}

/// The name of the graphics card the first step would be given now, or
/// why it would not be given one: [`available`], unless the card was
/// left a while ago for being slower than the processor or for failing
/// ([`REST`]), or gave a picture that was not the processor's.
pub fn at_hand() -> Result<String, String> {
    match left(Instant::now()) {
        Some(said) => Err(said),
        None => available(),
    }
}

/// What is said of a card that was left and is not to be asked at `now`.
fn left(now: Instant) -> Option<String> {
    let left = *LEFT.lock().unwrap_or_else(|p| p.into_inner());
    left.and_then(|left| left.still(now))
}

/// The two chrominances of [`separate_bank_watched`](super::separate_bank_watched),
/// worked out on the system's graphics card, and the card's name.
///
/// An `Err` says why the card did not do it; nothing is left half done,
/// and the processor can do the same work. The card does not do it
/// where it would take longer than the processor ([`too_slow`]), and a
/// card that did not do it is not asked again for a while ([`at_hand`]).
pub fn chroma_bank(
    m: &Plane,
    tile: &XTile,
    p: &XParams,
    priors: &[Prior],
    sel: &Selection,
    done: &dyn Fn(f64),
) -> Result<((Plane, Plane), String), String> {
    let leave = |left: Left| *LEFT.lock().unwrap_or_else(|p| p.into_inner()) = Some(left);
    if let Some(said) = left(Instant::now()) {
        return Err(said);
    }
    let card = card()?;
    // What a prior takes the processor, so that the card can be left
    // when it takes longer.
    let processor = bank_pace(m, tile, p, priors, sel).map(|pace| pace.prior(m, p));
    let begun = Instant::now();
    // A driver that fails inside the library the card is spoken to
    // through is the card not answering, and not the end of the program.
    let worked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        run(&card, m, tile, p, priors, sel, Terms { done, spent: None, processor, held: HELD })
    }))
    .unwrap_or_else(|_| Err(Why::Failed(format!("{}: its driver failed", card.name))));
    match worked {
        Ok(chroma) => {
            // A card that got through, and took longer for all of it
            // than the processor would have, has this file and not the
            // next ones.
            let took = begun.elapsed().as_secs_f64();
            if processor.is_some_and(|processor| took > SLOWER * processor * priors.len() as f64) {
                leave(Why::Slower(String::new()).left());
            }
            Ok((chroma, card.name.clone()))
        }
        Err(why) => {
            // A card that is lost stays lost: who asks next opens it anew.
            *CARD.lock().unwrap_or_else(|p| p.into_inner()) = None;
            leave(why.left());
            // Letting go of a card waits, without an end, until the card
            // is through all it was given. One that did not answer in time
            // may never be, and the processor is not kept waiting for it.
            put_away(card);
            Err(why.said())
        }
    }
}

/// Let go of `what` on a thread of its own, so that whoever calls does
/// not wait for it. Where no thread is to be had, `what` is not let go
/// of at all: it stays until the program ends.
fn put_away<T: Send + 'static>(what: T) {
    let held = Arc::new(Mutex::new(Some(what)));
    let theirs = Arc::clone(&held);
    let spawned = std::thread::Builder::new().name("card put away".into()).spawn(move || {
        let what = theirs.lock().unwrap_or_else(|p| p.into_inner()).take();
        drop(what);
    });
    if spawned.is_err() {
        std::mem::forget(held.lock().unwrap_or_else(|p| p.into_inner()).take());
    }
}

/// Whether the card is to be left: it took `recent` seconds for a prior
/// on `on` tiles and has `left` tiles under a prior still to do, where
/// the processor would take `processor` seconds for a prior on all
/// `tiles` and would do all `priors` from the start. If so, the seconds
/// a prior on all the tiles takes the card.
///
/// What is spent is spent: the card is left only when the rest of its
/// way is longer than the processor's whole way, so the later it is, the
/// slower the card has to have become.
fn too_slow(processor: f64, recent: f64, on: usize, left: usize, tiles: usize, priors: usize) -> Option<f64> {
    let a_tile = recent / on as f64;
    (a_tile * left as f64 > SLOWER * processor * priors as f64).then_some(a_tile * tiles as f64)
}

/// The radices a transform of length `n` goes through, none above
/// [`RADIX_TOP`]. Nothing for a length with a prime factor above 13,
/// whose stage would cost more than the processor's transform.
fn stages(n: usize) -> Option<Vec<usize>> {
    let mut primes = Vec::new();
    let mut rest = n;
    for f in [13, 11, 7, 5, 3, 2] {
        while rest.is_multiple_of(f) {
            primes.push(f);
            rest /= f;
        }
    }
    if rest != 1 || primes.is_empty() {
        return None;
    }
    // The largest factor left opens a stage, and takes the largest that
    // still fit beside it.
    let mut out = Vec::new();
    while !primes.is_empty() {
        let mut radix = primes.remove(0);
        let mut i = 0;
        while i < primes.len() {
            if radix * primes[i] <= RADIX_TOP {
                radix *= primes.remove(i);
            } else {
                i += 1;
            }
        }
        out.push(radix);
    }
    Some(out)
}

/// The program that solves the sets whose bins are tied as `blocks` has
/// them: each block by itself.
fn solve_source(blocks: &Blocks) -> String {
    let mut solve = String::new();
    let (mut start, mut first) = (0, 0);
    for bins in &blocks.bins {
        let size = bins.len();
        solve += &include_str!("gpu/block.wgsl")
            .replace("{START}", &start.to_string())
            .replace("{SIZE}", &size.to_string())
            .replace("{FIRST}", &first.to_string());
        start += size;
        first += size * (size + 1) / 2;
    }
    include_str!("gpu/solve.wgsl")
        .replace("{PACKED}", &blocks.packed().to_string())
        .replace("{SOLVE}", solve.trim_end())
}

/// What solving takes for one way the bins are tied.
struct Solver {
    blocks: Blocks,
    program: wgpu::ComputePipeline,
    /// Per place and carrier, the place it comes from and the coefficient.
    carriers: wgpu::Buffer,
    /// The bin at each place.
    order: wgpu::Buffer,
}

/// Four tiles on the card.
struct Batch {
    /// Their running sums.
    run: wgpu::Buffer,
    /// What the solver of each way the bins are tied is bound to.
    solve: Vec<wgpu::BindGroup>,
    energy: wgpu::BindGroup,
    columns: wgpu::BindGroup,
    weigh: wgpu::BindGroup,
}

fn words(values: &[u32]) -> &[u8] {
    bytemuck::cast_slice(values)
}

/// Seconds the card took for each kind of its passes ([`bank_timed`]).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Spent {
    /// Solving every set.
    pub solve: f64,
    /// The transform back.
    pub back: f64,
    /// The mosaic's energy at every pixel, and its window along the
    /// columns.
    pub gather: f64,
    /// The window along the rows, and a prior added to the running sums.
    pub weigh: f64,
}

/// [`chroma_bank`] on `card`.
pub fn bank_on(
    card: &Card,
    m: &Plane,
    tile: &XTile,
    p: &XParams,
    priors: &[Prior],
    sel: &Selection,
    done: &dyn Fn(f64),
) -> Result<(Plane, Plane), String> {
    run(card, m, tile, p, priors, sel, Terms { done, spent: None, processor: None, held: HELD })
        .map_err(Why::said)
}

/// [`bank_on`], and what each kind of pass took. The card is waited for
/// after every pass, so the whole takes longer than [`bank_on`] does: it
/// is for telling where a card spends its time.
pub fn bank_timed(
    card: &Card,
    m: &Plane,
    tile: &XTile,
    p: &XParams,
    priors: &[Prior],
    sel: &Selection,
) -> Result<((Plane, Plane), Spent), String> {
    let mut spent = Spent::default();
    let terms = Terms { done: &|_| {}, spent: Some(&mut spent), processor: None, held: HELD };
    let chroma = run(card, m, tile, p, priors, sel, terms).map_err(Why::said)?;
    Ok((chroma, spent))
}

/// How far the two chrominances a batch's `sums` hold for the tile in
/// `lane`, in rows `sx` pixels wide, lie from `theirs` at the most:
/// the tile's chrominances row by row over its kept part, and that
/// part's width. What is not a number lies as far as can be.
fn apart(sums: &[f32], lane: usize, sx: usize, theirs: &(Vec<f64>, Vec<f64>, usize)) -> f64 {
    let (c1, c2, nx) = theirs;
    let far = |ours: f64, theirs: f64| {
        Some((ours - theirs).abs()).filter(|d| d.is_finite()).unwrap_or(f64::INFINITY)
    };
    c1.par_chunks(*nx)
        .zip(c2.par_chunks(*nx))
        .enumerate()
        .map(|(y, (row1, row2))| {
            let (from, _) = sums[y * sx * 16..(y * sx + nx) * 16].as_chunks::<16>();
            from.iter()
                .zip(row1.iter().zip(row2))
                .map(|(v, (a, b))| {
                    let total = f64::from(v[8 + lane]);
                    far(f64::from(v[lane]) / total, *a).max(far(f64::from(v[4 + lane]) / total, *b))
                })
                .fold(0.0, f64::max)
        })
        .reduce(|| 0.0, f64::max)
}

/// What a run is given beside the mosaic and the priors.
struct Terms<'a> {
    /// Told the share of the work that is through.
    done: &'a dyn Fn(f64),
    /// Where the seconds of each kind of pass go, every pass then being
    /// waited for by itself.
    spent: Option<&'a mut Spent>,
    /// The seconds the processor takes for a prior on the frame: a card
    /// that takes longer is left ([`too_slow`]).
    processor: Option<f64>,
    /// Bytes the card is asked to hold at once, at the most ([`HELD`]).
    held: u64,
}

/// [`chroma_bank`] on `card`, under `terms`.
///
/// The card holds four tiles' spectra, mosaic and sums for every batch
/// it is given, and the batches are given in as few parts as
/// [`Terms::held`] allows: a part goes through all the priors and its
/// sums come back before the next is sent, and the processor factors
/// the priors anew for it, which it has the time for while the card
/// works.
///
/// One tile from the middle of the frame is worked out by the processor
/// as well, prior by prior while the card is at the same prior, and what
/// the card has for it is held against that ([`NEAR`]): numbers that are
/// not the picture are not kept, whatever made them. After two priors,
/// so that a card whose programs give something else is left before it
/// has worked through the rest; and at the end, where the processor had
/// the time to take its tile through every prior ([`FREE`]).
fn run(
    card: &Card,
    m: &Plane,
    tile: &XTile,
    p: &XParams,
    priors: &[Prior],
    sel: &Selection,
    terms: Terms,
) -> Result<(Plane, Plane), Why> {
    let Terms { done, mut spent, processor, held } = terms;
    let (w, h) = (m.width, m.height);
    let (sx, sy) = (p.tile.min(up6(w)), p.tile.min(up6(h)));
    let (tw, th) = (up6(sx + 2 * p.margin), up6(sy + 2 * p.margin));
    let mg = p.margin;
    assert!(sx % 6 == 0 && sy % 6 == 0, "the tiles' step must be a multiple of 6");
    let (qw, qh) = (tw / 6, th / 6);
    // The rows of sets that are solved, and so the rows of each sixth of
    // a spectrum that are read.
    let half = qh / 2 + 1;
    let sets = qw * half;
    let (Some(along_x), Some(along_y)) = (stages(tw), stages(th)) else {
        return Err(format!("tiles of {tw}x{th} have no short transform").into());
    };
    let origins: Vec<(usize, usize)> =
        (0..h).step_by(sy).flat_map(|y| (0..w).step_by(sx).map(move |x| (x, y))).collect();
    let at: Vec<(isize, isize)> =
        origins.iter().map(|&(x0, y0)| (x0 as isize - mg as isize, y0 as isize - mg as isize)).collect();
    let Some(first) = priors.first() else {
        return Err("no prior".to_string().into());
    };

    let mut ready = Ready::new(first, &tile.shifted(-(mg as isize), -(mg as isize)), tw, th);
    let (n1, n2) = (ready.from[0].len() / 36, ready.from[1].len() / 36);
    if n1 == 0 || n2 == 0 {
        return Err("the tile has no carriers".to_string().into());
    }
    // The ways the priors tie a set's bins: one, as a rule.
    let mut shapes: Vec<Blocks> = Vec::new();
    for q in priors {
        let blocks = Blocks::of(&ready.nz, q);
        if !shapes.contains(&blocks) {
            shapes.push(blocks);
        }
    }
    let packed = shapes.iter().map(Blocks::packed).max().unwrap_or(0);

    // The card's buffers: the largest of them, and how many batches it
    // holds at once beside the ones every batch goes through.
    let plane = (tw * th) as u64;
    let (factor_bytes, work_bytes, run_bytes) =
        ((sets * packed * 8) as u64, PLANES as u64 * plane * 8, (sx * sy * 64) as u64);
    let spec_bytes = (tw * 6 * half * 32) as u64;
    let limits = card.device.limits();
    let largest = factor_bytes.max(work_bytes).max(run_bytes).max(spec_bytes);
    if largest > limits.max_storage_buffer_binding_size || largest > limits.max_buffer_size {
        return Err(format!("{}: a buffer of {} MB is more than it binds", card.name, largest >> 20).into());
    }
    let a_batch = spec_bytes + plane * 16 + run_bytes;
    let always = factor_bytes + (sets * 36 * 8) as u64 + 2 * work_bytes + 2 * plane * 16 + run_bytes;
    let batches = origins.len().div_ceil(LANES);
    let parts = batches.div_ceil(((held.saturating_sub(always) / a_batch) as usize).max(1));
    let a_part = batches.div_ceil(parts) * LANES;

    use wgpu::BufferUsages as Use;
    let (storage, uniform) = (Use::STORAGE | Use::COPY_DST, Use::UNIFORM | Use::COPY_DST);
    let mut solvers = Vec::new();
    for blocks in shapes {
        let order: Vec<u32> = blocks.bins.iter().flatten().map(|&bin| bin as u32).collect();
        let mut place = [0usize; 36];
        for (n, &bin) in order.iter().enumerate() {
            place[bin as usize] = n;
        }
        let mut carriers: Vec<[f32; 4]> = Vec::new();
        for from in &ready.from {
            let per = from.len() / 36;
            for &bin in &order {
                let bin = bin as usize;
                carriers.extend(
                    from[bin * per..(bin + 1) * per]
                        .iter()
                        .map(|&(i, ak)| [place[i] as f32, ak.re as f32, ak.im as f32, 0.0]),
                );
            }
        }
        solvers.push(Solver {
            program: card.program("solve", &solve_source(&blocks)),
            carriers: card.holding("carriers", &carriers, Use::STORAGE)?,
            order: card.holding("order", &order, Use::STORAGE)?,
            blocks,
        });
    }
    let (energy_program, columns_program, weigh_program) = (
        card.program("energy", include_str!("gpu/energy.wgsl")),
        card.program("columns", include_str!("gpu/columns.wgsl")),
        card.program("weigh", include_str!("gpu/weigh.wgsl")),
    );
    let roots: Vec<[f32; 2]> = [tw, th]
        .iter()
        .flat_map(|&n| {
            (0..n).map(move |e| {
                let turn = 2.0 * std::f64::consts::PI * e as f64 / n as f64;
                [turn.cos() as f32, turn.sin() as f32]
            })
        })
        .collect();
    let kernel: Vec<f32> = gaussian_kernel(sel.sigma).iter().map(|v| *v as f32).collect();
    let (taps, reach) = (kernel.len() as u32, (kernel.len() / 2) as u32);
    let roots = card.holding("roots", &roots, Use::STORAGE)?;
    let kernel = card.holding("kernel", &kernel, Use::STORAGE)?;
    let factor = card.room("factor", factor_bytes, storage);
    let powers = card.room("powers", (sets * 36 * 8) as u64, storage);
    let work = [card.room("work", work_bytes, Use::STORAGE), card.room("work", work_bytes, Use::STORAGE)];
    let columns = card.room("columns", plane * 16, Use::STORAGE);
    let energy = card.room("energy", plane * 16, Use::STORAGE);
    let staging = card.room("back", run_bytes, Use::MAP_READ | Use::COPY_DST);
    let solve_words = card.room("solve", 48, uniform);
    let weigh_words = card.room("weigh", 48, uniform);
    let gather_words = card.holding("gather", &[tw as u32, th as u32, taps, reach], Use::UNIFORM)?;

    // The stages of the transform back: along the rows, then along the
    // columns, from one of the two work buffers into the other.
    let mut stages_of = Vec::new();
    for (axis, n, radices) in [(0, tw, &along_x), (1, th, &along_y)] {
        let mut stride = 1;
        for &radix in radices.iter() {
            debug_assert!(n.is_multiple_of(stride * radix));
            stages_of.push(Stage { axis, radix, stride });
            stride *= radix;
        }
    }
    let count = stages_of.len();
    let mut fft_steps = Vec::new();
    for (i, stage) in stages_of.iter().enumerate() {
        let scale = if i + 1 == count { 1.0 / (tw * th) as f32 } else { 1.0 };
        let program = card.program("stage", &stage.source(tw, th, scale));
        let (from, to) = (&work[i % 2], &work[(i + 1) % 2]);
        let group = if stage.turns(tw, th) {
            card.bound(&program, &[from, to, &roots])
        } else {
            card.bound(&program, &[from, to])
        };
        fft_steps.push((program, group, stage.groups(tw, th)));
    }
    let back = &work[count % 2];
    card.asked()?;

    let groups_of = |n: usize| n.div_ceil(8) as u32;
    let mut factor_f32 = vec![0f32; sets * packed * 2];
    let mut powers_f32 = vec![0f32; sets * 72];
    let mut c1 = Plane::zeros(w, h);
    let mut c2 = Plane::zeros(w, h);
    // The tile the processor works out as well, from the middle of the
    // frame: the card's numbers are held against the processor's.
    let both = origins.len() / 2;
    let compare = |sums: &[f32], tile: &ByPlanes, when: &str| -> Result<(), Why> {
        let off = apart(sums, both % LANES, sx, &tile.chroma(0));
        #[cfg(test)]
        let off = off + SPOILT.get();
        if off > NEAR {
            let (x0, y0) = origins[both];
            return Err(Why::Wrong(format!(
                "{}: its picture is not the processor's, {off:.1e} off on the tile at {x0}, {y0}{when}",
                card.name
            )));
        }
        Ok(())
    };
    // The sums of a batch as the card has them now, shown to `see`.
    let sums_of = |batch: &Batch, patience: Duration, see: &mut dyn FnMut(&[f32])| -> Result<(), String> {
        let mut encoder = card.device.create_command_encoder(&Default::default());
        encoder.copy_buffer_to_buffer(&batch.run, 0, &staging, 0, run_bytes);
        card.queue.submit([encoder.finish()]);
        let (tell, told) = mpsc::channel();
        staging.slice(..).map_async(wgpu::MapMode::Read, move |r| {
            let _ = tell.send(r);
        });
        card.wait(None, patience)?;
        told.recv_timeout(PATIENCE)
            .map_err(|e| format!("{}: {e}", card.name))?
            .map_err(|e| format!("{}: {e}", card.name))?;
        {
            let view = staging.slice(..).get_mapped_range().map_err(|e| format!("{}: {e}", card.name))?;
            match bytemuck::try_cast_slice(&view) {
                Ok(sums) => see(sums),
                Err(_) => see(&bytemuck::pod_collect_to_vec::<u8, f32>(&view)),
            }
        }
        staging.unmap();
        Ok(())
    };
    // The longest the card took for a prior so far: what it is waited
    // for goes by that.
    let mut longest: Option<f64> = None;
    let patience = |longest: Option<f64>| {
        longest.map_or(PATIENCE, |s| {
            Duration::from_secs_f64((PATIENT * s).clamp(LEAST.as_secs_f64(), PATIENCE.as_secs_f64()))
        })
    };
    let tiles = origins.len();

    for (part, (some_at, some_origins)) in at.chunks(a_part).zip(origins.chunks(a_part)).enumerate() {
        let (past, on) = (part * a_part, some_at.len());
        // Per batch of tiles: their spectra, their mosaic and their sums.
        let mut held = Vec::new();
        for some in some_at.chunks(LANES) {
            let specs = spectra(m, &ready.fft, some);
            // Of each sixth of a spectrum the rows that are solved,
            // sixth after sixth: the other rows hold their
            // conjugates and are not read.
            let mut lanes = vec![0f32; tw * 6 * half * 8];
            lanes.par_chunks_mut(8 * tw).enumerate().for_each(|(row, to)| {
                let from = (row % half + (row / half) * qh) * tw;
                for (x, v) in to.as_chunks_mut::<8>().0.iter_mut().enumerate() {
                    for (t, s) in specs.iter().enumerate() {
                        (v[t], v[4 + t]) = (s[from + x].re as f32, s[from + x].im as f32);
                    }
                }
            });
            drop(specs);
            let spec = card.holding("spectra", &lanes, Use::STORAGE)?;
            drop(lanes);
            let mut window = vec![0f32; tw * th * 4];
            window.par_chunks_mut(4 * tw).enumerate().for_each(|(y, row)| {
                for (t, &(ox, oy)) in some.iter().enumerate() {
                    let from = m.row(reflect(oy + y as isize, h));
                    for x in 0..tw {
                        row[4 * x + t] = from[reflect(ox + x as isize, w)] as f32;
                    }
                }
            });
            let window = card.holding("mosaic", &window, Use::STORAGE)?;
            let run = card.room("sums", run_bytes, Use::STORAGE | Use::COPY_SRC);
            held.push(Batch {
                solve: solvers
                    .iter()
                    .map(|s| {
                        card.bound(
                            &s.program,
                            &[&solve_words, &factor, &powers, &s.carriers, &s.order, &spec, &work[0]],
                        )
                    })
                    .collect(),
                energy: card.bound(&energy_program, &[&gather_words, back, &window, &energy]),
                columns: card.bound(&columns_program, &[&gather_words, &kernel, &energy, &columns]),
                weigh: card.bound(&weigh_program, &[&weigh_words, &kernel, &columns, back, &run]),
                run,
            });
        }
        card.asked()?;
        // The processor's own sums for the one tile, in the part that
        // has it, and what a prior of it took the processor last.
        let mut beside = (past..past + on)
            .contains(&both)
            .then(|| ByPlanes::new(m, p, sel, Weigher::of(sel), &[origins[both]], &ready));
        let mut a_step = 0.0;

        // When each prior of this part was seen to be through, in
        // seconds from here.
        let clock = Instant::now();
        let mut seen: Vec<f64> = Vec::new();
        // The card is through the prior whose last pass is `index`:
        // the seconds it was waited for.
        let mut through = |index: wgpu::SubmissionIndex, longest: &mut Option<f64>| -> Result<f64, Why> {
            let from = clock.elapsed().as_secs_f64();
            card.wait(Some(index), patience(*longest))?;
            let now = clock.elapsed().as_secs_f64();
            let took = now - seen.last().copied().unwrap_or(0.0);
            *longest = Some(longest.map_or(took, |s| s.max(took)));
            seen.push(now);
            done((past * priors.len() + seen.len() * on) as f64 / (tiles * priors.len()) as f64);
            // From the second prior on the card's pace is known,
            // the first having had the programs and the memory to
            // wait for.
            if let (Some(processor), [start, .., last]) = (processor, seen.as_slice()) {
                let recent = (last - start) / (seen.len() - 1) as f64;
                let left = on * (priors.len() - seen.len()) + (tiles - past - on) * priors.len();
                if let Some(cards) = too_slow(processor, recent, on, left, tiles, priors.len()) {
                    return Err(Why::Slower(format!(
                        "{}: slower than the processor, {cards:.2} s a prior where the processor takes \
                         {processor:.2}",
                        card.name
                    )));
                }
            }
            Ok(now - from)
        };
        let mut pending: Option<wgpu::SubmissionIndex> = None;
        for (k, q) in priors.iter().enumerate() {
            // While the card is at the prior before, the processor
            // factors this one.
            if k > 0 || part > 0 {
                ready.set(q);
            }
            let Some(shape) = solvers.iter().position(|s| s.blocks == ready.blocks) else {
                return Err("a prior ties the bins as none was to".to_string().into());
            };
            let solver = &solvers[shape];
            // The sets of a row side by side, entry by entry.
            let per = ready.blocks.packed();
            let factor_f32 = &mut factor_f32[..sets * per * 2];
            factor_f32
                .par_chunks_mut(2 * per * qw)
                .zip(ready.factors[..sets * per].par_chunks(per * qw))
                .for_each(|(to, from)| {
                    for (u0, set) in from.chunks_exact(per).enumerate() {
                        for (e, c) in set.iter().enumerate() {
                            let o = 2 * (e * qw + u0);
                            (to[o], to[o + 1]) = (c.re as f32, c.im as f32);
                        }
                    }
                });
            for (to, from) in powers_f32.chunks_exact_mut(72 * qw).zip(ready.powers.chunks(qw)) {
                for (u0, set) in from.iter().enumerate() {
                    for bin in 0..36 {
                        let o = 2 * (bin * qw + u0);
                        (to[o], to[o + 1]) = (set[0][bin] as f32, set[1][bin] as f32);
                    }
                }
            }
            // After two priors the card is waited for before it is
            // given more: a card that is left then has nothing more to
            // work off.
            if k == 2 && (processor.is_some() || beside.is_some()) {
                // Its pace can be told now for the first time.
                let waited = match pending.take() {
                    Some(index) => through(index, &mut longest)?,
                    None => 0.0,
                };
                // And so can its picture: a card whose programs give
                // something else is not let work through the rest.
                if let Some(tile) = &beside {
                    let mut agrees = Ok(());
                    let batch = &held[(both - past) / LANES];
                    sums_of(batch, patience(longest), &mut |sums| {
                        agrees = compare(sums, tile, " after two priors");
                    })?;
                    agrees?;
                    // The tile goes through the other priors as well
                    // where the processor has the time for it, which is
                    // where it waits for the card.
                    let free = waited >= FREE * a_step;
                    #[cfg(test)]
                    let free = free && !HURRIED.get();
                    if !free {
                        beside = None;
                    }
                }
            }
            card.queue.write_buffer(&factor, 0, bytemuck::cast_slice(factor_f32));
            card.queue.write_buffer(&powers, 0, bytemuck::cast_slice(&powers_f32));
            let own = ready.own.map(|v| (v as f32).to_bits());
            card.queue.write_buffer(
                &solve_words,
                0,
                words(&[
                    tw as u32, th as u32, qw as u32, qh as u32, n1 as u32, n2 as u32, 0, 0, own[0], own[1],
                    own[2], 0,
                ]),
            );
            let head = if k == 0 { sel.bias } else { 0.0 };
            card.queue.write_buffer(
                &weigh_words,
                0,
                words(&[
                    tw as u32,
                    th as u32,
                    sx as u32,
                    sy as u32,
                    mg as u32,
                    taps,
                    reach,
                    u32::from(k == 0),
                    (ready.logdet as f32).to_bits(),
                    (head as f32).to_bits(),
                    (sel.sharp as f32).to_bits(),
                    0,
                ]),
            );
            let mut last = None;
            for batch in &held {
                // The passes of one batch: which kind, the program,
                // what it is bound to and its groups of calls.
                let mut passes =
                    vec![(0, &solver.program, &batch.solve[shape], [qw.div_ceil(64) as u32, half as u32, 1])];
                passes.extend(
                    fft_steps
                        .iter()
                        .map(|(program, group, (x, y))| (1, program, group, [*x, *y, PLANES as u32])),
                );
                passes.push((2, &energy_program, &batch.energy, [groups_of(tw), groups_of(th), 1]));
                passes.push((2, &columns_program, &batch.columns, [groups_of(tw), groups_of(th), 1]));
                passes.push((3, &weigh_program, &batch.weigh, [groups_of(sx), groups_of(sy), 1]));
                let mut encoder = card.device.create_command_encoder(&Default::default());
                for (kind, program, group, [x, y, z]) in passes {
                    {
                        let mut pass = encoder.begin_compute_pass(&Default::default());
                        pass.set_pipeline(program);
                        pass.set_bind_group(0, group, &[]);
                        pass.dispatch_workgroups(x, y, z);
                    }
                    // Timed, every pass is waited for by itself.
                    if let Some(spent) = spent.as_deref_mut() {
                        let t = Instant::now();
                        let whole = std::mem::replace(
                            &mut encoder,
                            card.device.create_command_encoder(&Default::default()),
                        );
                        card.wait(Some(card.queue.submit([whole.finish()])), PATIENCE)?;
                        let slot = [&mut spent.solve, &mut spent.back, &mut spent.gather, &mut spent.weigh];
                        *slot[kind] += t.elapsed().as_secs_f64();
                    }
                }
                last = Some(card.queue.submit([encoder.finish()]));
            }
            // While the card is at it, the processor's one tile under
            // the same prior.
            if let Some(tile) = &mut beside {
                let clock = Instant::now();
                tile.add(&ready);
                a_step = clock.elapsed().as_secs_f64();
            }
            // The card is let fall one prior behind and no more.
            if let Some(index) = std::mem::replace(&mut pending, last) {
                through(index, &mut longest)?;
            }
        }
        if let Some(index) = pending.take() {
            through(index, &mut longest)?;
        }

        // The sums of every batch, and each pixel's two chrominances.
        for (b, (batch, some)) in held.iter().zip(some_origins.chunks(LANES)).enumerate() {
            // The batch of the tile that went through every prior on
            // the processor as well is held against it once more.
            let tile = beside.as_ref().filter(|_| b == (both - past) / LANES);
            let mut agrees = Ok(());
            sums_of(batch, patience(longest), &mut |sums| {
                if let Some(tile) = tile {
                    agrees = compare(sums, tile, "");
                }
                for (t, &(x0, y0)) in some.iter().enumerate() {
                    let (nx, ny) = (sx.min(w - x0), sy.min(h - y0));
                    c1.data[y0 * w..(y0 + ny) * w]
                        .par_chunks_mut(w)
                        .zip(c2.data[y0 * w..(y0 + ny) * w].par_chunks_mut(w))
                        .enumerate()
                        .for_each(|(y, (row1, row2))| {
                            let (from, _) = sums[y * sx * 16..(y * sx + nx) * 16].as_chunks::<16>();
                            for ((o1, o2), v) in
                                row1[x0..x0 + nx].iter_mut().zip(&mut row2[x0..x0 + nx]).zip(from)
                            {
                                let total = f64::from(v[8 + t]);
                                (*o1, *o2) = (f64::from(v[t]) / total, f64::from(v[4 + t]) / total);
                            }
                        });
                }
            })?;
            agrees?;
        }
        card.asked()?;
    }
    // A card that worked on without saying anything, and did not give
    // numbers, has not done the work.
    let numbers = |plane: &Plane| plane.data.par_iter().all(|v| v.is_finite());
    if !numbers(&c1) || !numbers(&c2) {
        return Err(Why::Wrong(format!("{}: what it gave back are not numbers", card.name)));
    }
    Ok((c1, c2))
}

#[cfg(test)]
mod tests {
    use super::super::tests::noisy_mosaic;
    use super::super::{separate_bank_watched, XSeparation};
    use super::*;

    /// Something that is let go of only when it is allowed to be, as a
    /// card whose driver does not come back.
    struct Stuck {
        allowed: std::sync::mpsc::Receiver<()>,
        gone: std::sync::mpsc::Sender<()>,
    }

    impl Drop for Stuck {
        fn drop(&mut self) {
            let _ = self.allowed.recv();
            let _ = self.gone.send(());
        }
    }

    /// Who puts a card away does not wait until it is let go of.
    #[test]
    fn putting_away_does_not_wait_for_what_is_put_away() {
        let (allow, allowed) = std::sync::mpsc::channel();
        let (gone, is_gone) = std::sync::mpsc::channel();
        put_away(Stuck { allowed, gone });
        // Back here, and it is still held: nothing allowed it to go.
        assert!(is_gone.recv_timeout(Duration::from_millis(200)).is_err());
        allow.send(()).unwrap();
        is_gone.recv_timeout(Duration::from_secs(20)).expect("let go of once allowed");
    }

    /// A card for the tests, a renderer on the processor among them.
    /// Without one the test has nothing to say, unless `MIMIZAN_TEST_CARD`
    /// is set: then a card is what is being tested.
    fn card() -> Option<Card> {
        match Card::open(true) {
            Ok(card) => {
                eprintln!("card: {}", card.name());
                Some(card)
            }
            Err(e) if std::env::var_os("MIMIZAN_TEST_CARD").is_some() => panic!("no graphics card: {e}"),
            Err(e) => {
                eprintln!("no graphics card to test on: {e}");
                None
            }
        }
    }

    fn far(a: &Plane, b: &Plane) -> f64 {
        a.data.iter().zip(&b.data).map(|(x, y)| (x - y).abs()).fold(0.0, f64::max)
    }

    /// The card gives the chrominances the processor gives, as far as
    /// single precision goes: on nine tiles, the last batch of one, under
    /// priors that tie the bins in fours and in twos, one of them with a
    /// direction, and with a head start for the first.
    #[test]
    fn the_card_gives_the_processors_chrominances() {
        let Some(card) = card() else { return };
        let (m, t) = noisy_mosaic(220, 200, 11);
        let p = XParams { tile: 96, margin: 24, ..XParams::default() };
        let plain = Prior { noise: 1e-2, lens: 0.5, ..Prior::default() };
        let coloured = Prior { noise_rb: [1.9, 2.6], ..plain };
        let priors = [
            plain,
            Prior { chroma: [plain.chroma[0] * 4.0, plain.chroma[1] * 4.0], ..coloured },
            Prior { oriented: Some((0.7, 8.0)), ..coloured },
            Prior { noise: 0.1, noise_rb: [3.0, 3.0], ..plain },
        ];
        let sel = Selection { bias: 0.5, ..Selection::default() };
        let XSeparation { c1, c2, .. } = separate_bank_watched(&m, &t, &p, &priors, &sel, &|_| {});
        let most = c1.data.iter().chain(&c2.data).map(|v| v.abs()).fold(0.0, f64::max);
        assert!(most > 1e-3, "no colour to compare: {most}");
        let shares = Mutex::new(Vec::new());
        let (g1, g2) = bank_on(&card, &m, &t, &p, &priors, &sel, &|share| {
            shares.lock().unwrap().push(share);
        })
        .unwrap();
        assert!(far(&c1, &g1) < 2e-5 && far(&c2, &g2) < 2e-5, "{} {}", far(&c1, &g1), far(&c2, &g2));
        let shares = shares.into_inner().unwrap();
        assert!(shares.windows(2).all(|w| w[0] <= w[1]) && shares.last() == Some(&1.0), "{shares:?}");
        // Timed, the same picture.
        let ((t1, t2), spent) = bank_timed(&card, &m, &t, &p, &priors, &sel).unwrap();
        assert!(far(&g1, &t1) == 0.0 && far(&g2, &t2) == 0.0);
        assert!(spent.solve > 0.0 && spent.back > 0.0 && spent.gather > 0.0 && spent.weigh > 0.0);
        // The card's programs are kept: a second file compiles nothing.
        let programs = card.programs.lock().unwrap().len();
        bank_on(&card, &m, &t, &p, &priors, &sel, &|_| {}).unwrap();
        assert_eq!(card.programs.lock().unwrap().len(), programs);
    }

    /// A tile of the size a camera's frame is cut into, 1056 = 33·32 each
    /// way, goes through the card as the small ones do: the programs a
    /// real file needs are the ones compiled here.
    #[test]
    fn a_frames_tile_goes_through_the_card() {
        let Some(card) = card() else { return };
        let (m, t) = noisy_mosaic(1000, 960, 3);
        let p = XParams::default();
        let plain = Prior { lens: 0.3, noise_rb: [1.9, 2.6], ..Prior::default() };
        let priors = [plain, Prior { oriented: Some((0.4, 8.0)), ..plain }];
        let sel = Selection::default();
        let XSeparation { c1, c2, .. } = separate_bank_watched(&m, &t, &p, &priors, &sel, &|_| {});
        let (g1, g2) = bank_on(&card, &m, &t, &p, &priors, &sel, &|_| {}).unwrap();
        assert!(far(&c1, &g1) < 2e-5 && far(&c2, &g2) < 2e-5, "{} {}", far(&c1, &g1), far(&c2, &g2));
    }

    /// A tile whose length has a large prime in it is left to the
    /// processor, and said so.
    #[test]
    fn a_tile_with_no_short_transform_is_refused() {
        assert_eq!(stages(1056), Some(vec![33, 32]));
        assert_eq!(stages(144), Some(vec![18, 8]));
        assert_eq!(stages(246), None);
        let Some(card) = card() else { return };
        let (m, t) = noisy_mosaic(150, 110, 11);
        let priors = [Prior::default()];
        let refused = bank_on(&card, &m, &t, &XParams::default(), &priors, &Selection::default(), &|_| {});
        assert!(refused.is_err_and(|e| e.contains("246")));
    }

    /// Nine tiles in three batches, the middle one in the second, under
    /// the priors of [`the_card_gives_the_processors_chrominances`].
    fn nine_tiles() -> (Plane, XTile, XParams, [Prior; 4], Selection) {
        let (m, t) = noisy_mosaic(220, 200, 11);
        let p = XParams { tile: 96, margin: 24, ..XParams::default() };
        let plain = Prior { noise: 1e-2, lens: 0.5, ..Prior::default() };
        let coloured = Prior { noise_rb: [1.9, 2.6], ..plain };
        let priors = [
            plain,
            Prior { chroma: [plain.chroma[0] * 4.0, plain.chroma[1] * 4.0], ..coloured },
            Prior { oriented: Some((0.7, 8.0)), ..coloured },
            Prior { noise: 0.1, noise_rb: [3.0, 3.0], ..plain },
        ];
        (m, t, p, priors, Selection { bias: 0.5, ..Selection::default() })
    }

    /// The card is left where the rest of its way is longer than the
    /// processor's whole way by more than [`SLOWER`], and not otherwise:
    /// 35 tiles under 21 priors, a second a prior on the processor.
    #[test]
    fn a_card_is_left_where_the_rest_of_its_way_is_the_longer() {
        let after = |seen: usize| 35 * (21 - seen);
        assert_eq!(too_slow(1.0, 0.9, 35, after(2), 35, 21), None);
        assert_eq!(too_slow(1.0, 1.0, 35, after(2), 35, 21), None);
        // 19 priors at 1.2 s are 22.8 s and at 1.3 s 24.7 s; the
        // processor's 21 s, and a tenth more, are 23.1 s.
        assert_eq!(too_slow(1.0, 1.2, 35, after(2), 35, 21), None);
        let cards = too_slow(1.0, 1.3, 35, after(2), 35, 21).expect("slower");
        assert!((cards - 1.3).abs() < 1e-12, "{cards}");
        // What is spent is spent: with five priors left, a card four
        // times as slow as the processor is still there before it.
        assert_eq!(too_slow(1.0, 4.0, 35, after(16), 35, 21), None);
        assert!(too_slow(1.0, 5.0, 35, after(16), 35, 21).is_some());
        // In parts: 0.6 s a prior on 16 of the tiles is 1.3125 s on all
        // of them, with 19 priors of this part and the 19 other tiles
        // left.
        let cards = too_slow(1.0, 0.6, 16, 16 * 19 + 19 * 21, 35, 21).expect("slower");
        assert!((cards - 1.3125).abs() < 1e-12, "{cards}");
        assert_eq!(too_slow(1.0, 0.5, 16, 16 * 19 + 19 * 21, 35, 21), None);
    }

    /// A card that failed or was slower is not asked for [`REST`] and is
    /// asked then; one whose picture was another is not asked again.
    #[test]
    fn a_card_that_was_left_is_not_asked_for_a_while() {
        let at = Instant::now();
        let later = |seconds: u64| at + Duration::from_secs(seconds);
        for (why, was) in [
            (Why::Failed("it".into()), "it failed"),
            (Why::Slower("it".into()), "it was slower than the processor"),
        ] {
            let left = Left { at, ..why.left() };
            assert_eq!(left.still(later(0)), Some(format!("{was} 0 s ago")));
            assert_eq!(left.still(later(599)), Some(format!("{was} 599 s ago")));
            assert_eq!(left.still(later(600)), None);
            // A clock that is asked of a time before the card was left.
            assert_eq!(Left { at: later(5), ..left }.still(at), Some(format!("{was} 0 s ago")));
        }
        let wrong = Left { at, ..Why::Wrong("it".into()).left() };
        assert_eq!(wrong.still(later(1_000_000)).as_deref(), Some("its picture was not the processor's"));
    }

    /// The tile's chrominances are read from its lane of the sums and
    /// from its kept part of the rows, and what is not a number is far.
    #[test]
    fn a_tiles_sums_are_held_against_its_chrominances() {
        let (sx, nx, lane) = (5, 3, 2);
        let theirs = (vec![0.1, 0.2, 0.3, 0.4, 0.5, 0.6], vec![-0.1, 0.0, 0.1, -0.2, 0.0, 0.2], nx);
        // The other lanes and the pixels beyond the kept part hold
        // something else.
        let mut sums = vec![7.0f32; 2 * sx * 16];
        for y in 0..2 {
            for x in 0..nx {
                let v = &mut sums[(y * sx + x) * 16..][..16];
                let total = 2.0 + (x + y) as f32;
                v[8 + lane] = total;
                v[lane] = theirs.0[y * nx + x] as f32 * total;
                v[4 + lane] = theirs.1[y * nx + x] as f32 * total;
            }
        }
        assert!(apart(&sums, lane, sx, &theirs) < 1e-7);
        // The second chrominance of the pixel at (1, 1), whose total is 4.
        sums[(sx + 1) * 16 + 4 + lane] += 1.0;
        assert!((apart(&sums, lane, sx, &theirs) - 0.25).abs() < 1e-6);
        sums[(sx + 1) * 16 + 4 + lane] -= 1.0;
        for not_a_number in [f32::NAN, f32::INFINITY] {
            let mut sums = sums.clone();
            sums[lane] = not_a_number;
            assert_eq!(apart(&sums, lane, sx, &theirs), f64::INFINITY);
        }
        // No weight at all: nothing over nothing.
        sums[8 + lane] = 0.0;
        sums[lane] = 0.0;
        assert_eq!(apart(&sums, lane, sx, &theirs), f64::INFINITY);
    }

    /// A card that would take longer than the processor is left after
    /// two priors, and said to be slower; one that would not gives the
    /// picture it gives unwatched.
    #[test]
    fn a_card_slower_than_the_processor_is_left() {
        let Some(card) = card() else { return };
        let (m, t, p, priors, sel) = nine_tiles();
        let watched = |processor: f64| {
            let through = std::cell::Cell::new(0.0);
            let terms = Terms {
                done: &|share| through.set(share),
                spent: None,
                processor: Some(processor),
                held: HELD,
            };
            (run(&card, &m, &t, &p, &priors, &sel, terms), through.get())
        };
        // A processor that takes no time at all, and one that takes an
        // hour for a prior.
        let (left, through) = watched(1e-9);
        let left = left.err();
        assert!(
            matches!(&left, Some(Why::Slower(said)) if said.contains("slower than the processor")),
            "{left:?}"
        );
        assert_eq!(through, 0.5, "left after two priors of four");
        let (stayed, through) = watched(3600.0);
        let (s1, s2) = stayed.map_err(Why::said).unwrap();
        assert_eq!(through, 1.0);
        let (g1, g2) = bank_on(&card, &m, &t, &p, &priors, &sel, &|_| {}).unwrap();
        assert!(far(&g1, &s1) == 0.0 && far(&g2, &s2) == 0.0);
    }

    /// A frame the card does not hold at once goes through it in parts,
    /// here batch by batch, and is the same picture to the last bit; the
    /// share that is through goes on from part to part.
    #[test]
    fn a_frame_in_parts_is_the_frame_at_once() {
        let Some(card) = card() else { return };
        let (m, t, p, priors, sel) = nine_tiles();
        let (g1, g2) = bank_on(&card, &m, &t, &p, &priors, &sel, &|_| {}).unwrap();
        let shares = Mutex::new(Vec::new());
        let terms = Terms {
            done: &|share| shares.lock().unwrap().push(share),
            spent: None,
            processor: None,
            held: 0,
        };
        let (p1, p2) = run(&card, &m, &t, &p, &priors, &sel, terms).map_err(Why::said).unwrap();
        assert!(far(&g1, &p1) == 0.0 && far(&g2, &p2) == 0.0, "{} {}", far(&g1, &p1), far(&g2, &p2));
        let shares = shares.into_inner().unwrap();
        // Three parts of four, four and one tile under four priors.
        assert_eq!(shares.len(), 12, "{shares:?}");
        assert!(shares.windows(2).all(|w| w[0] < w[1]) && shares.last() == Some(&1.0), "{shares:?}");
        assert!((shares[3] - 4.0 / 9.0).abs() < 1e-12 && (shares[7] - 8.0 / 9.0).abs() < 1e-12, "{shares:?}");
    }

    /// A card that stops answering, at whichever wait, is said to have
    /// stopped, and nothing comes back; when it answers again it gives
    /// the picture.
    #[test]
    fn a_card_that_stops_answering_gives_nothing() {
        let Some(card) = card() else { return };
        let (m, t, p, priors, sel) = nine_tiles();
        for answers in [0, 1, 2, 3, 5, 7] {
            ANSWERS.set(Some(answers));
            let stopped = bank_on(&card, &m, &t, &p, &priors, &sel, &|_| {});
            ANSWERS.set(None);
            assert!(stopped.is_err_and(|e| e.contains("a test stopped it")), "after {answers} waits");
        }
        let XSeparation { c1, c2, .. } = separate_bank_watched(&m, &t, &p, &priors, &sel, &|_| {});
        let (g1, g2) = bank_on(&card, &m, &t, &p, &priors, &sel, &|_| {}).unwrap();
        assert!(far(&c1, &g1) < 2e-5 && far(&c2, &g2) < 2e-5, "{} {}", far(&c1, &g1), far(&c2, &g2));
    }

    /// Chrominances that are not the processor's on the tile both work
    /// out are not kept: told after two priors where there are more,
    /// and at the end where the processor's tile went through all of
    /// them. Where the processor has no time for its tile beyond two
    /// priors the picture is the same.
    #[test]
    fn a_picture_that_is_not_the_processors_is_not_kept() {
        let Some(card) = card() else { return };
        let (m, t, p, priors, sel) = nine_tiles();
        let on = |priors: &[Prior]| bank_on(&card, &m, &t, &p, priors, &sel, &|_| {});
        let terms = || Terms { done: &|_| {}, spent: None, processor: None, held: HELD };
        let (g1, g2) = on(&priors).unwrap();
        // A hundredth off: far beyond single precision, and well within
        // what a picture holds.
        SPOILT.set(0.01);
        let early = run(&card, &m, &t, &p, &priors, &sel, terms()).err();
        let late = run(&card, &m, &t, &p, &priors[..2], &sel, terms()).err();
        HURRIED.set(true);
        let hurried = run(&card, &m, &t, &p, &priors, &sel, terms()).err();
        SPOILT.set(0.0);
        let unspoilt = on(&priors);
        HURRIED.set(false);
        let not_the_picture = "its picture is not the processor's, 1.0e-2 off on the tile at 96, 96";
        for wrong in [&early, &hurried] {
            assert!(
                matches!(wrong, Some(Why::Wrong(said)) if said.ends_with(&format!("{not_the_picture} after two priors"))),
                "{wrong:?}"
            );
        }
        assert!(matches!(&late, Some(Why::Wrong(said)) if said.ends_with(not_the_picture)), "{late:?}");
        let (h1, h2) = unspoilt.unwrap();
        assert!(far(&g1, &h1) == 0.0 && far(&g2, &h2) == 0.0);
    }

    /// Not a test of the picture alone: what a card takes for the 21
    /// priors of a frame beside the processor, on twelve tiles of the
    /// size a camera's frame is cut into (a 26 MP frame has 35). Run by
    /// name, with `--ignored --nocapture`.
    #[test]
    #[ignore = "minutes, and it measures"]
    fn the_cards_time_for_a_frames_priors() {
        let Some(card) = card() else { return };
        let (m, t) = noisy_mosaic(3840, 2880, 5);
        let p = XParams::default();
        let priors = crate::convert::bank(Prior { lens: 0.3, noise_rb: [1.9, 2.6], ..Prior::default() });
        let sel = Selection::default();
        let clock = Instant::now();
        let (g1, g2) = bank_on(&card, &m, &t, &p, &priors, &sel, &|_| {}).unwrap();
        let first = clock.elapsed().as_secs_f64();
        let clock = Instant::now();
        bank_on(&card, &m, &t, &p, &priors, &sel, &|_| {}).unwrap();
        let again = clock.elapsed().as_secs_f64();
        let (_, spent) = bank_timed(&card, &m, &t, &p, &priors, &sel).unwrap();
        let clock = Instant::now();
        let XSeparation { c1, c2, .. } = separate_bank_watched(&m, &t, &p, &priors, &sel, &|_| {});
        let processor = clock.elapsed().as_secs_f64();
        let frame = 35.0 / 12.0;
        eprintln!("{} priors on 12 tiles, {}", priors.len(), card.name());
        eprintln!("card: {first:.2} s the first time, {again:.2} s again ({:.1} s for 26 MP)", again * frame);
        eprintln!(
            "  waited for pass by pass: solve {:.2}, transform {:.2}, evidence {:.2}, weigh {:.2}",
            spent.solve, spent.back, spent.gather, spent.weigh
        );
        eprintln!(
            "processor: {processor:.2} s on {} threads ({:.1} s for 26 MP)",
            rayon::current_num_threads(),
            processor * frame
        );
        eprintln!("largest difference: c1 {:.3e}, c2 {:.3e}", far(&c1, &g1), far(&c2, &g2));
        assert!(far(&c1, &g1) < 2e-5 && far(&c2, &g2) < 2e-5);
    }
}
