// One stage of the transform back, along one axis of every plane: from
// `src` into `dst` (Stockham's order, so nothing is sorted afterwards).
//
// A line of length `n` is `S` lines of length `n` side by side at this
// stage, value `p` of line `q` at `q + S·p`. With `m = n/R`, the values
// `p + j·m` (`j < R`) give the `R` lines of length `m` the next stage
// transforms: `y[q + S·(R·p + k)] = w^(k·p) · Σ_j x[q + S·(p + j·m)]·v^(k·j)`,
// `w` the `n`-th and `v` the `R`-th root of one.
//
// One call reads the `R` values of one `(q, p)` once and writes the `R`
// values they give. What a stage is made of is written into this text
// before it is compiled (gpu.rs), so the card's compiler knows every
// count: the names in braces are not WGSL. The sums over `j` are
// written out as well, value by value: a card does not then
// keep the values in an array it has to index.

const TW: u32 = {TW}u;
const TH: u32 = {TH}u;
const PLANES: u32 = {PLANES}u;
const R: u32 = {R}u;
const S: u32 = {S}u;
// `S·m`: the calls of one line.
const CALLS: u32 = {CALLS}u;
// Lines of the plane across this axis.
const LINES: u32 = {LINES}u;
// From one value to the next along the axis, and from line to line.
const ALONG: u32 = {ALONG}u;
const ACROSS: u32 = {ACROSS}u;
// Where the axis' roots of one begin in `roots`.
const FIRST: u32 = {FIRST}u;

@group(0) @binding(0) var<storage, read> src: array<vec2<f32>>;
@group(0) @binding(1) var<storage, read_write> dst: array<vec2<f32>>;
// The roots of one of both axes. The last stage of an axis has no use
// for them, and is not bound to them.
@group(0) @binding(2) var<storage, read> roots: array<vec2<f32>>;

fn times(a: vec2<f32>, b: vec2<f32>) -> vec2<f32> {
    return vec2<f32>(a.x * b.x - a.y * b.y, a.x * b.y + a.y * b.x);
}

@compute @workgroup_size(8, 8, 1)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let call = id.{CALL};
    let line = id.{LINE};
    if (call >= CALLS || line >= LINES || id.z >= PLANES) {
        return;
    }
    // call = q + S·p
    let at = call / S;
    let q = call - at * S;
    let base = id.z * TW * TH + line * ACROSS;
    let to = base + (q + S * R * at) * ALONG;
{KERNEL}
}
