// The second pass of the evidence's window, along the rows, and one prior
// added to the running sums of every pixel that is kept of four tiles:
// the weights `exp(−½·sharp·(score − best))`, held against the best score
// so far.
//
// The first pass, columns.wgsl, has been along the columns: what the
// window takes for a pixel here lies side by side, in one row.

struct Run {
    a1: vec4<f32>,
    a2: vec4<f32>,
    total: vec4<f32>,
    best: vec4<f32>,
}

struct Params {
    tw: u32,
    th: u32,
    // The part of a tile that is kept, and the margin around it.
    sx: u32,
    sy: u32,
    margin: u32,
    taps: u32,
    half: u32,
    // 1 at the first prior: the sums hold nothing yet.
    first: u32,
    logdet: f32,
    head: f32,
    sharp: f32,
    pad0: u32,
}

@group(0) @binding(0) var<uniform> p: Params;
@group(0) @binding(1) var<storage, read> kernel: array<f32>;
@group(0) @binding(2) var<storage, read> columns: array<vec4<f32>>;
@group(0) @binding(3) var<storage, read> z: array<vec2<f32>>;
@group(0) @binding(4) var<storage, read_write> run: array<Run>;

fn reflect(i: i32, n: i32) -> u32 {
    let period = 2 * (n - 1);
    var j = i % period;
    if (j < 0) {
        j += period;
    }
    if (j >= n) {
        j = period - j;
    }
    return u32(j);
}

// A score no prior has: what `best` holds before the first.
const NONE: f32 = 1e30;

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    if (id.x >= p.sx || id.y >= p.sy) {
        return;
    }
    let y = id.y + p.margin;
    let x0 = id.x + p.margin;
    var sum = vec4<f32>(0.0);
    for (var t = 0u; t < p.taps; t++) {
        let x = reflect(i32(x0) + i32(t) - i32(p.half), i32(p.tw));
        sum += kernel[t] * columns[y * p.tw + x];
    }
    let s = log(max(sum, vec4<f32>(1e-30))) + p.logdet - p.head;
    let plane = p.tw * p.th;
    let at = y * p.tw + x0;
    let z0 = z[at];
    let z1 = z[plane + at];
    let z2 = z[2u * plane + at];
    let z3 = z[3u * plane + at];
    let c1 = vec4<f32>(z0.x, z1.x, z2.x, z3.x);
    let c2 = vec4<f32>(z0.y, z1.y, z2.y, z3.y);
    let slot = id.y * p.sx + id.x;
    var r: Run;
    if (p.first == 1u) {
        r = Run(vec4<f32>(0.0), vec4<f32>(0.0), vec4<f32>(0.0), vec4<f32>(NONE));
    } else {
        r = run[slot];
    }
    // A better score: the sums so far are scaled down to it.
    let better = s < r.best;
    let down = select(vec4<f32>(1.0), exp(-0.5 * p.sharp * (r.best - s)), better);
    r.a1 *= down;
    r.a2 *= down;
    r.total *= down;
    r.best = select(r.best, s, better);
    // Below one part in 10¹⁸ of the best the sums do not move.
    let behind = 0.5 * p.sharp * (s - r.best);
    let wt = select(exp(-behind), vec4<f32>(0.0), behind > vec4<f32>(42.0));
    r.a1 += wt * c1;
    r.a2 += wt * c2;
    r.total += wt;
    run[slot] = r;
}
