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
//! gathers the evidence around every pixel (`energy.wgsl`, `rows.wgsl`)
//! and adds the prior to the pixel's running sums (`weigh.wgsl`). The
//! sums come back once, after the last prior.
//!
//! Four tiles go through at a time, a tile to a lane of a `vec4`. No
//! buffer is larger than WebGPU's least limits allow, so a card is not
//! asked for more than every card has to give.
//!
//! A set's system falls into blocks of bins ([`Blocks`]), and the card
//! solves each block by itself, as the processor does.
//!
//! Anything the card refuses is an `Err`, and so is a card that does not
//! come back in time or gives back what are not numbers. The caller then
//! separates on the processor: the picture does not depend on the card
//! being there.

mod kernel;

use super::{spectra, up6, Blocks, Prior, Ready, Selection, XParams, XTile};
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

/// How long the card is waited for before the processor takes over.
const PATIENCE: Duration = Duration::from_secs(120);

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
        card.wait(None)?;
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

    /// Wait until the card is through `index`, or through all it was given.
    fn wait(&self, index: Option<wgpu::SubmissionIndex>) -> Result<(), String> {
        self.device
            .poll(wgpu::PollType::Wait { submission_index: index, timeout: Some(PATIENCE) })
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
    let card = std::panic::catch_unwind(|| Card::open(false))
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

/// The two chrominances of [`separate_bank_watched`](super::separate_bank_watched),
/// worked out on the system's graphics card, and the card's name.
///
/// An `Err` says why the card did not do it; nothing is left half done,
/// and the processor can do the same work.
pub fn chroma_bank(
    m: &Plane,
    tile: &XTile,
    p: &XParams,
    priors: &[Prior],
    sel: &Selection,
    done: &dyn Fn(f64),
) -> Result<((Plane, Plane), String), String> {
    let card = card()?;
    // A driver that fails inside the library the card is spoken to
    // through is the card not answering, and not the end of the program.
    let worked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        bank_on(&card, m, tile, p, priors, sel, done)
    }))
    .unwrap_or_else(|_| Err(format!("{}: its driver failed", card.name)));
    match worked {
        Ok(chroma) => Ok((chroma, card.name.clone())),
        Err(e) => {
            // A card that is lost stays lost: the next file asks anew.
            *CARD.lock().unwrap_or_else(|p| p.into_inner()) = None;
            Err(e)
        }
    }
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
    rows: wgpu::BindGroup,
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
    /// The evidence around every pixel.
    pub gather: f64,
    /// Adding a prior to the running sums.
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
    run(card, m, tile, p, priors, sel, done, None)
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
    let chroma = run(card, m, tile, p, priors, sel, &|_| {}, Some(&mut spent))?;
    Ok((chroma, spent))
}

#[allow(clippy::too_many_arguments)]
fn run(
    card: &Card,
    m: &Plane,
    tile: &XTile,
    p: &XParams,
    priors: &[Prior],
    sel: &Selection,
    done: &dyn Fn(f64),
    mut spent: Option<&mut Spent>,
) -> Result<(Plane, Plane), String> {
    let (w, h) = (m.width, m.height);
    let (sx, sy) = (p.tile.min(up6(w)), p.tile.min(up6(h)));
    let (tw, th) = (up6(sx + 2 * p.margin), up6(sy + 2 * p.margin));
    let mg = p.margin;
    assert!(sx % 6 == 0 && sy % 6 == 0, "the tiles' step must be a multiple of 6");
    let (qw, qh) = (tw / 6, th / 6);
    let sets = qw * (qh / 2 + 1);
    let (Some(along_x), Some(along_y)) = (stages(tw), stages(th)) else {
        return Err(format!("tiles of {tw}x{th} have no short transform"));
    };
    let origins: Vec<(usize, usize)> =
        (0..h).step_by(sy).flat_map(|y| (0..w).step_by(sx).map(move |x| (x, y))).collect();
    let at: Vec<(isize, isize)> =
        origins.iter().map(|&(x0, y0)| (x0 as isize - mg as isize, y0 as isize - mg as isize)).collect();
    let Some(first) = priors.first() else {
        return Err("no prior".into());
    };

    let mut ready = Ready::new(first, &tile.shifted(-(mg as isize), -(mg as isize)), tw, th);
    let (n1, n2) = (ready.from[0].len() / 36, ready.from[1].len() / 36);
    if n1 == 0 || n2 == 0 {
        return Err("the tile has no carriers".into());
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

    // What the card has to hold at once, and its largest buffer.
    let plane = (tw * th) as u64;
    let (factor_bytes, work_bytes, run_bytes) =
        ((sets * packed * 8) as u64, PLANES as u64 * plane * 8, (sx * sy * 64) as u64);
    let limits = card.device.limits();
    let largest = factor_bytes.max(work_bytes).max(run_bytes).max(plane * 32);
    if largest > limits.max_storage_buffer_binding_size || largest > limits.max_buffer_size {
        return Err(format!("{}: a buffer of {} MB is more than it binds", card.name, largest >> 20));
    }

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
    let (energy_program, rows_program, weigh_program) = (
        card.program("energy", include_str!("gpu/energy.wgsl")),
        card.program("rows", include_str!("gpu/rows.wgsl")),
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
    let (taps, half) = (kernel.len() as u32, (kernel.len() / 2) as u32);
    let roots = card.holding("roots", &roots, Use::STORAGE)?;
    let kernel = card.holding("kernel", &kernel, Use::STORAGE)?;
    let factor = card.room("factor", factor_bytes, storage);
    let powers = card.room("powers", (sets * 36 * 8) as u64, storage);
    let work = [card.room("work", work_bytes, Use::STORAGE), card.room("work", work_bytes, Use::STORAGE)];
    let rows = card.room("rows", plane * 16, Use::STORAGE);
    let energy = card.room("energy", plane * 16, Use::STORAGE);
    let solve_words = card.room("solve", 48, uniform);
    let weigh_words = card.room("weigh", 48, uniform);
    let rows_words = card.holding("rows", &[tw as u32, th as u32, taps, half], Use::UNIFORM)?;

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

    // Per batch of tiles: their spectra, their mosaic and their sums.
    let mut batches = Vec::new();
    for some in at.chunks(LANES) {
        let specs = spectra(m, &ready.fft, some);
        let mut lanes = vec![0f32; tw * th * 8];
        lanes.par_chunks_mut(8).enumerate().for_each(|(i, v)| {
            for (t, s) in specs.iter().enumerate() {
                (v[t], v[4 + t]) = (s[i].re as f32, s[i].im as f32);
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
        batches.push(Batch {
            solve: solvers
                .iter()
                .map(|s| {
                    card.bound(
                        &s.program,
                        &[&solve_words, &factor, &powers, &s.carriers, &s.order, &spec, &work[0]],
                    )
                })
                .collect(),
            energy: card.bound(&energy_program, &[&rows_words, back, &window, &energy]),
            rows: card.bound(&rows_program, &[&rows_words, &kernel, &energy, &rows]),
            weigh: card.bound(&weigh_program, &[&weigh_words, &kernel, &rows, back, &run]),
            run,
        });
    }
    card.asked()?;

    let groups_of = |n: usize| n.div_ceil(8) as u32;
    let mut factor_f32 = vec![0f32; sets * packed * 2];
    let mut powers_f32 = vec![0f32; sets * 72];
    let mut before = None;
    for (k, q) in priors.iter().enumerate() {
        // While the card is at the prior before, the processor factors
        // this one.
        if k > 0 {
            ready.set(q);
        }
        let Some(shape) = solvers.iter().position(|s| s.blocks == ready.blocks) else {
            return Err("a prior ties the bins as none was to".into());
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
                half,
                u32::from(k == 0),
                (ready.logdet as f32).to_bits(),
                (head as f32).to_bits(),
                (sel.sharp as f32).to_bits(),
                0,
            ]),
        );
        let mut last = None;
        for batch in &batches {
            // The passes of one batch: which kind, the program, what it
            // is bound to and its groups of calls.
            let mut passes = vec![(
                0,
                &solver.program,
                &batch.solve[shape],
                [qw.div_ceil(64) as u32, (qh / 2 + 1) as u32, 1],
            )];
            passes.extend(
                fft_steps.iter().map(|(program, group, (x, y))| (1, program, group, [*x, *y, PLANES as u32])),
            );
            passes.push((2, &energy_program, &batch.energy, [groups_of(tw), groups_of(th), 1]));
            passes.push((2, &rows_program, &batch.rows, [groups_of(tw), groups_of(th), 1]));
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
                    card.wait(Some(card.queue.submit([whole.finish()])))?;
                    let slot = [&mut spent.solve, &mut spent.back, &mut spent.gather, &mut spent.weigh];
                    *slot[kind] += t.elapsed().as_secs_f64();
                }
            }
            last = Some(card.queue.submit([encoder.finish()]));
        }
        // The card is let fall one prior behind and no more.
        if let Some(index) = before.replace(last) {
            card.wait(index)?;
            done(k as f64 / priors.len() as f64);
        }
    }
    card.wait(before.flatten())?;
    done(1.0);

    // The sums of every batch, and each pixel's two chrominances.
    let staging = card.room("back", run_bytes, Use::MAP_READ | Use::COPY_DST);
    let mut c1 = Plane::zeros(w, h);
    let mut c2 = Plane::zeros(w, h);
    for (batch, some) in batches.iter().zip(origins.chunks(LANES)) {
        let mut encoder = card.device.create_command_encoder(&Default::default());
        encoder.copy_buffer_to_buffer(&batch.run, 0, &staging, 0, run_bytes);
        card.queue.submit([encoder.finish()]);
        let (tell, told) = mpsc::channel();
        staging.slice(..).map_async(wgpu::MapMode::Read, move |r| {
            let _ = tell.send(r);
        });
        card.wait(None)?;
        told.recv_timeout(PATIENCE)
            .map_err(|e| format!("{}: {e}", card.name))?
            .map_err(|e| format!("{}: {e}", card.name))?;
        {
            let view = staging.slice(..).get_mapped_range().map_err(|e| format!("{}: {e}", card.name))?;
            let sums: std::borrow::Cow<[f32]> = match bytemuck::try_cast_slice(&view) {
                Ok(sums) => sums.into(),
                Err(_) => bytemuck::pod_collect_to_vec(&view).into(),
            };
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
        }
        staging.unmap();
    }
    card.asked()?;
    // A card that worked on without saying anything, and did not give
    // numbers, has not done the work.
    let numbers = |plane: &Plane| plane.data.par_iter().all(|v| v.is_finite());
    if !numbers(&c1) || !numbers(&c2) {
        return Err(format!("{}: what it gave back are not numbers", card.name));
    }
    Ok((c1, c2))
}

#[cfg(test)]
mod tests {
    use super::super::tests::noisy_mosaic;
    use super::super::{separate_bank_watched, XSeparation};
    use super::*;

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
