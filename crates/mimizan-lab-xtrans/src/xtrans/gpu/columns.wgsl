// The energy of four tiles low-passed along the columns: the first pass
// of the window the evidence is gathered in. The second, along the rows,
// is weigh.wgsl's.

struct Params {
    tw: u32,
    th: u32,
    taps: u32,
    half: u32,
}

@group(0) @binding(0) var<uniform> p: Params;
@group(0) @binding(1) var<storage, read> kernel: array<f32>;
@group(0) @binding(2) var<storage, read> energy: array<vec4<f32>>;
@group(0) @binding(3) var<storage, read_write> columns: array<vec4<f32>>;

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
        let y = reflect(i32(id.y) + i32(t) - i32(p.half), i32(p.th));
        sum += kernel[t] * energy[y * p.tw + id.x];
    }
    columns[id.y * p.tw + id.x] = sum;
}
