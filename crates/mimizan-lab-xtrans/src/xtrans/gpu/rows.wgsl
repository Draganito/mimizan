// The energy of four tiles low-passed along the rows: the first pass of
// the window the evidence is gathered in.

struct Params {
    tw: u32,
    th: u32,
    taps: u32,
    half: u32,
}

@group(0) @binding(0) var<uniform> p: Params;
@group(0) @binding(1) var<storage, read> kernel: array<f32>;
@group(0) @binding(2) var<storage, read> energy: array<vec4<f32>>;
@group(0) @binding(3) var<storage, read_write> rows: array<vec4<f32>>;

// Index `i` of `n` mirrored at both ends: … 2 1 | 0 1 2 … n−1 | n−2 …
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

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    if (id.x >= p.tw || id.y >= p.th) {
        return;
    }
    var sum = vec4<f32>(0.0);
    for (var t = 0u; t < p.taps; t++) {
        let x = reflect(i32(id.x) + i32(t) - i32(p.half), i32(p.tw));
        sum += kernel[t] * energy[id.y * p.tw + x];
    }
    rows[id.y * p.tw + id.x] = sum;
}
