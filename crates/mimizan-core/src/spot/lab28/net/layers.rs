//! Square channels-last feature maps. Only convolutions, pooling and 2×
//! bilinear interpolation are needed by the three network architectures.

use std::array::from_fn;

pub(super) struct Image<const C: usize> {
    pub side: usize,
    pub data: Vec<[f32; C]>,
}

impl<const C: usize> Image<C> {
    pub fn new(side: usize, f: impl Fn(usize, usize) -> [f32; C]) -> Self {
        let data = (0..side * side).map(|i| f(i / side, i % side)).collect();
        Self { side, data }
    }

    pub fn at(&self, y: usize, x: usize) -> [f32; C] {
        self.data[y * self.side + x]
    }

    pub fn cat<const D: usize, const E: usize>(&self, other: &Image<D>) -> Image<E> {
        assert_eq!(self.side, other.side);
        Image::new(self.side, |y, x| {
            let mut p = [0.; E];
            p[..C].copy_from_slice(&self.at(y, x));
            p[C..].copy_from_slice(&other.at(y, x));
            p
        })
    }

    // Odd, centred windows. Average only valid pixels; stride-2 pooling
    // in Pixel instead counts the zero padding in the denominator.
    pub fn avg(&self, size: usize, stride: usize, include_pad: bool) -> Self {
        let h = size / 2;
        Self::new(self.side.div_ceil(stride), |y, x| {
            let window = |i: usize| (i * stride).saturating_sub(h)..(i * stride + h + 1).min(self.side);
            let mut sum = [0.; C];
            for v in window(y) {
                for u in window(x) {
                    for (s, a) in sum.iter_mut().zip(self.at(v, u)) {
                        *s += a;
                    }
                }
            }
            let area = if include_pad { size * size } else { window(y).len() * window(x).len() };
            sum.map(|a| a / area as f32)
        })
    }

    pub fn half(&self) -> Self {
        Self::new(self.side / 2, |y, x| {
            let (y, x) = (2 * y, 2 * x);
            let a = self.at(y, x);
            let b = self.at(y, x + 1);
            let c = self.at(y + 1, x);
            let d = self.at(y + 1, x + 1);
            from_fn(|j| (a[j] + b[j] + c[j] + d[j]) * 0.25)
        })
    }

    pub fn up(&self, align_corners: bool) -> Self {
        // 25→49 (aligned centres) or n→2n (aligned outer edges).
        let axis = |i: usize| {
            let t = (i as f32 * 0.5 - if align_corners { 0. } else { 0.25 }).max(0.);
            let j = t as usize;
            (j, (j + 1).min(self.side - 1), t - j as f32)
        };
        Self::new(2 * self.side - usize::from(align_corners), |y, x| {
            let (y0, y1, dy) = axis(y);
            let (x0, x1, dx) = axis(x);
            let a = self.at(y0, x0);
            let b = self.at(y0, x1);
            let c = self.at(y1, x0);
            let d = self.at(y1, x1);
            from_fn(|j| (1. - dy) * (a[j] * (1. - dx) + b[j] * dx) + dy * (c[j] * (1. - dx) + d[j] * dx))
        })
    }

    pub fn conv<const O: usize>(&self, layer: &Layer, dilation: usize, leak: f32) -> Image<O> {
        self.convolution(layer, dilation, leak, layer.size / 2 * dilation)
    }

    pub fn valid<const O: usize>(&self, layer: &Layer, dilation: usize, leak: f32) -> Image<O> {
        self.convolution(layer, dilation, leak, 0)
    }

    fn convolution<const O: usize>(&self, layer: &Layer, dilation: usize, leak: f32, pad: usize) -> Image<O> {
        assert_eq!((C, O), (layer.inputs, layer.bias.len()));
        let width = self.side + 2 * pad;
        let n = width - (layer.size - 1) * dilation;
        // Three extra pixels allow a complete four-pixel read at the right
        // edge, even when fewer outputs remain in the last tile.
        let pitch = width + 3;
        let mut padded = vec![[0.; C]; pitch * width];
        for (src, dst) in self.data.chunks_exact(self.side).zip(padded.chunks_exact_mut(pitch).skip(pad)) {
            dst[pad..pad + self.side].copy_from_slice(src);
        }
        let taps: Vec<_> =
            (0..layer.size.pow(2)).map(|i| (i / layer.size * pitch + i % layer.size) * dilation).collect();
        let mut patch = vec![[0.; 4]; taps.len() * C];
        let mut data = vec![[0.; O]; n * n];
        for (y, row) in data.chunks_exact_mut(n).enumerate() {
            for (x, tile) in row.chunks_mut(4).enumerate() {
                // Pack only the current four receptive fields. Reuse them
                // for all output panels without a full im2col allocation.
                for (&offset, dst) in taps.iter().zip(patch.as_chunks_mut::<C>().0) {
                    let i = y * pitch + x * 4 + offset;
                    let src = &padded[i..i + 4];
                    for (c, p) in dst.iter_mut().enumerate() {
                        *p = [src[0][c], src[1][c], src[2][c], src[3][c]];
                    }
                }
                for (j, weights) in layer.panels.chunks_exact(patch.len()).enumerate() {
                    let acc = product(&patch, weights);
                    let start = j * 8;
                    let end = (start + 8).min(O);
                    for (pixel, values) in tile.iter_mut().zip(acc) {
                        for c in start..end {
                            let v = values[c - start] + layer.bias[c];
                            pixel[c] = if v < 0. { v * leak } else { v };
                        }
                    }
                }
            }
        }
        Image { side: n, data }
    }
}

// Fixed-size independent accumulators let LLVM vectorize across channels
// without target-specific intrinsics, unsafe code, or relaxed FP ordering.
fn product(patch: &[[f32; 4]], weights: &[[f32; 8]]) -> [[f32; 8]; 4] {
    let mut result = [[0.; 8]; 4];
    for (p, w) in patch.iter().zip(weights) {
        for i in 0..4 {
            for j in 0..8 {
                result[i][j] += p[i] * w[j];
            }
        }
    }
    result
}

pub(super) struct Layer {
    inputs: usize,
    size: usize,
    bias: Vec<f32>,
    panels: Vec<[f32; 8]>,
}

/// Decode the embedded HWIO data once, grouping eight output channels per
/// panel and zero-filling only the last panel of a non-multiple of eight.
pub(super) fn layers(mut bytes: &[u8]) -> Vec<Layer> {
    let mut net = Vec::new();
    while !bytes.is_empty() {
        let [inputs, outputs, size] = bytes.first_chunk::<3>().unwrap().map(usize::from);
        let k = size * size * inputs;
        let (record, rest) = bytes[3..].split_at((1 + k) * outputs * 4);
        bytes = rest;
        let mut values = record.as_chunks::<4>().0.iter().map(|&a| f32::from_le_bytes(a));
        let bias = values.by_ref().take(outputs).collect();
        let mut panels = vec![[0.; 8]; k * outputs.div_ceil(8)];
        for (i, value) in values.enumerate() {
            let out = i % outputs;
            panels[(out / 8) * k + i / outputs][out % 8] = value;
        }
        net.push(Layer { inputs, size, bias, panels });
    }
    net
}
