// One set of 36 tied bins, of up to four tiles side by side: `G·x = y` by
// the factor of `G`, then both chrominances from `x`. The arithmetic of
// `tiles_lmmse` in xtrans.rs, a tile to a lane of a vec4.
//
// The bins are solved in the blocks the system ties them in, each block
// by itself: gpu.rs writes block.wgsl into this text once for every
// block a prior has, and the names in braces are not WGSL. An unknown is
// held at its place in that order, not at its bin.

struct Lanes {
    re: vec4<f32>,
    im: vec4<f32>,
}

struct Params {
    tw: u32,
    th: u32,
    qw: u32,
    qh: u32,
    // Carriers of `C1` and of `C2` a bin is summed from.
    n1: u32,
    n2: u32,
    pad0: u32,
    pad1: u32,
    // What `C2` gets of the red and blue photosites' own noise.
    own: vec4<f32>,
}

@group(0) @binding(0) var<uniform> p: Params;
// Every set's factor: block after block the lower triangle, row by row.
// The sets of one row lie side by side, entry by entry:
// `(v0·PACKED + entry)·qw + u0`. The sets a card solves at once then
// read values that lie together.
@group(0) @binding(1) var<storage, read> factor: array<vec2<f32>>;
// The powers of `C1` and of `C2`, laid out likewise: `(v0·36 + bin)·qw + u0`.
@group(0) @binding(2) var<storage, read> powers: array<vec2<f32>>;
// Per place and carrier: the place it comes from, and the coefficient.
@group(0) @binding(3) var<storage, read> carriers: array<vec4<f32>>;
// The bin at each place.
@group(0) @binding(4) var<storage, read> order: array<u32>;
// The mosaic's spectrum, four tiles to a bin: of each sixth of its rows
// the first `qh/2 + 1`, which are the rows this program reads.
@group(0) @binding(5) var<storage, read> spec: array<Lanes>;
// Six planes: `C1 + i·C2` of each tile, then `G⁻¹m` of two tiles to a plane.
@group(0) @binding(6) var<storage, read_write> out: array<vec2<f32>>;

// Entries of a set's factor.
const PACKED: u32 = {PACKED}u;

@compute @workgroup_size(64, 1)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let u0 = id.x;
    let v0 = id.y;
    if (u0 >= p.qw || v0 > p.qh / 2u) {
        return;
    }
    let base = v0 * PACKED * p.qw + u0;
    let room = v0 * 36u * p.qw + u0;
    // The rows of sets that are solved: of each sixth of the spectrum
    // these rows are held, sixth after sixth, and no others.
    let held = p.qh / 2u + 1u;
    var hr: array<vec4<f32>, 36>;
    var hi: array<vec4<f32>, 36>;
    for (var n = 0u; n < 36u; n++) {
        let bin = order[n];
        let y = spec[(v0 + (bin / 6u) * held) * p.tw + u0 + (bin % 6u) * p.qw];
        hr[n] = y.re;
        hi[n] = y.im;
    }
{SOLVE}
    let plane = p.tw * p.th;
    let mirrored = v0 != 0u && 2u * v0 != p.qh;
    let second = 36u * p.n1;
    for (var n = 0u; n < 36u; n++) {
        let bin = order[n];
        // Each chrominance from the bins its carriers bring it from.
        var c1r = vec4<f32>(0.0);
        var c1i = vec4<f32>(0.0);
        var c2r = vec4<f32>(0.0);
        var c2i = vec4<f32>(0.0);
        for (var c = 0u; c < p.n1; c++) {
            let f = carriers[n * p.n1 + c];
            let i = u32(f.x);
            c1r += f.y * hr[i] + f.z * hi[i];
            c1i += f.y * hi[i] - f.z * hr[i];
        }
        for (var c = 0u; c < p.n2; c++) {
            let f = carriers[second + n * p.n2 + c];
            let i = u32(f.x);
            c2r += f.y * hr[i] + f.z * hi[i];
            c2i += f.y * hi[i] - f.z * hr[i];
        }
        // Each sum times its power; `C2` with the red and blue
        // photosites' own noise.
        let pw = powers[room + bin * p.qw];
        let zr = hr[n];
        let zi = hi[n];
        let s2 = pw.y + p.own.x;
        let ar = c1r;
        let ai = c1i;
        c1r = ar * pw.x;
        c1i = ai * pw.x;
        c2r = c2r * s2 - p.own.y * ar + p.own.z * zr;
        c2i = c2i * s2 - p.own.y * ai + p.own.z * zi;
        let x = u0 + (bin % 6u) * p.qw;
        let y = v0 + (bin / 6u) * p.qh;
        let to = y * p.tw + x;
        let re = c1r - c2i;
        let im = c1i + c2r;
        out[to] = vec2<f32>(re.x, im.x);
        out[plane + to] = vec2<f32>(re.y, im.y);
        out[2u * plane + to] = vec2<f32>(re.z, im.z);
        out[3u * plane + to] = vec2<f32>(re.w, im.w);
        out[4u * plane + to] = vec2<f32>(zr.x - zi.y, zi.x + zr.y);
        out[5u * plane + to] = vec2<f32>(zr.z - zi.w, zi.z + zr.w);
        // At `−f` the conjugates, of each picture and not of the two
        // packed.
        if (mirrored) {
            let back = (p.th - y) * p.tw + (p.tw - x) % p.tw;
            let mre = c1r + c2i;
            let mim = c2r - c1i;
            out[back] = vec2<f32>(mre.x, mim.x);
            out[plane + back] = vec2<f32>(mre.y, mim.y);
            out[2u * plane + back] = vec2<f32>(mre.z, mim.z);
            out[3u * plane + back] = vec2<f32>(mre.w, mim.w);
            out[4u * plane + back] = vec2<f32>(zr.x + zi.y, zr.y - zi.x);
            out[5u * plane + back] = vec2<f32>(zr.z + zi.w, zr.w - zi.z);
        }
    }
}
