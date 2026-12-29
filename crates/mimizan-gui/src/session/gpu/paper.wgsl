// One pass for grade, placing, plate lamps and the hand/card's two times.
// Calibration comes from the CPU's PaperTable, never from a second fit.
struct Params {
    width: u32, height: u32, channels: u32, slot: u32,
    x: u32, y: u32, w: u32, h: u32,
    gains: vec4<f32>,
    film: u32, srgb: u32, mask: u32, upload: u32,
    span: f32, film_light: f32, gamma: f32, above_steps: f32,
    show_words: u32, pass_len: u32, encode_len: u32, tables: u32,
}
@group(0) @binding(0) var<storage, read> p: Params;
@group(0) @binding(1) var<storage, read> input_plane: array<f32>;
@group(0) @binding(2) var<storage, read> times: array<vec2<f32>>;
@group(0) @binding(3) var<storage, read> lut: array<u32>;
@group(0) @binding(4) var<storage, read_write> result: array<u32>;

fn interpolate(offset: u32, count: u32, f: f32) -> f32 {
    let x = clamp(f, 0.0, 1.0) * f32(count - 1u);
    let i = min(u32(x), count - 2u);
    return mix(bitcast<f32>(lut[offset + i]), bitcast<f32>(lut[offset + i + 1u]), x - f32(i));
}

fn emulsion(offset: u32, light: f32, time: f32) -> f32 {
    if time <= 0.0 { return 0.0; }
    return interpolate(offset, p.pass_len, 0.5 + (light + log2(time)) / (2.0 * p.span));
}

fn tone(l: f32, t: vec2<f32>) -> u32 {
    // The common case, including strokes made under both lamps. Match
    // the preview's quantisation, including its extended highlight range.
    if t.x == t.y && t.x > 0.0 {
        var x = max(l, 0.0);
        if t.x != 1.0 && x > 0.0 {
            if p.film != 0u { x *= t.x; }
            else { x *= pow(t.x, -1.0 / p.gamma); }
        }
        var code = min(x, 1.0) * 65535.0 + max(0.0, x - 1.0) * p.above_steps;
        if code <= f32(4u * p.show_words - 1u) {
            let i = min(u32(code + 0.5), 4u * p.show_words - 1u);
            return (lut[i / 4u] >> ((i % 4u) * 8u)) & 255u;
        }
    }
    // Separate soft and hard passes, or a highlight beyond the table.
    var fraction = 0.0;
    if l > 0.0 {
        var scene = log2(l);
        if l <= 1.0 {
            let q = max(1.0, floor(sqrt(l) * 65535.0 + 0.5));
            scene = 2.0 * log2(q / 65535.0);
        }
        let light = select(-p.gamma * scene, scene + p.film_light, p.film != 0u);
        let a = emulsion(p.show_words, light, t.x);
        let b = emulsion(p.show_words + p.pass_len, light, t.y);
        fraction = 1.0 - (1.0 - a) * (1.0 - b);
    } else if p.film == 0u && any(t > vec2<f32>(0.0)) {
        fraction = 1.0;
    }
    var v = interpolate(p.show_words + 2u * p.pass_len, p.encode_len, fraction);
    if p.srgb != 0u {
        let linear = pow(clamp(v, 0.0, 1.0), 2.2);
        v = select(1.055 * pow(linear, 1.0 / 2.4) - 0.055, 12.92 * linear, linear <= 0.0031308);
    }
    return u32(clamp(v, 0.0, 1.0) * 255.0 + 0.5);
}

@compute @workgroup_size(128)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    // Four monochrome pixels or one grey + RGB pixel per readback word.
    let word = id.x;
    let size = p.w * p.h;
    let group = 4u / p.channels;
    if word * group >= size { return; }
    var packed = 0u;
    for (var j = 0u; j < group; j++) {
        let i = word * group + j;
        if i >= size { break; }
        let src = (p.y + i / p.w) * p.width + p.x + i % p.w;
        var t = vec2<f32>(1.0);
        if p.mask != 0u { t = times[i]; }
        for (var c = 0u; c < p.channels; c++) {
            let value = input_plane[src * p.channels + c] * p.gains[c];
            packed |= tone(value, t) << (8u * (j + c));
        }
    }
    result[word] = packed;
}
