// `m·(G⁻¹m)` at every pixel of four tiles: how improbable the mosaic is
// there under the prior, before the prior's level is set.

struct Params {
    tw: u32,
    th: u32,
    taps: u32,
    half: u32,
}

@group(0) @binding(0) var<uniform> p: Params;
// The six planes the transform back left.
@group(0) @binding(1) var<storage, read> z: array<vec2<f32>>;
// The mosaic of the four tiles.
@group(0) @binding(2) var<storage, read> window: array<vec4<f32>>;
@group(0) @binding(3) var<storage, read_write> energy: array<vec4<f32>>;

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    if (id.x >= p.tw || id.y >= p.th) {
        return;
    }
    let plane = p.tw * p.th;
    let at = id.y * p.tw + id.x;
    let a = z[4u * plane + at];
    let b = z[5u * plane + at];
    energy[at] = vec4<f32>(a.x, a.y, b.x, b.y) * window[at];
}
