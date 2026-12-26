//! Pick a single, intact source for fine detail. Patch votes give a good
//! estimate of colour and shape, but their average is a poor estimate of
//! grain: the phases of unrelated high frequencies cancel out.

use super::{Colour, Image, Rect};
use crate::spot::thinned;

// Energy at two scales, split by direction and by luminance/chrominance.
// Comparing the components separately keeps a sharp monochrome edge from
// qualifying as a source for a patch of softer, coloured texture.
#[derive(Default)]
struct Detail([f32; 6]);

pub(super) struct Source {
    offset: isize,
    luma: f32,
    chroma: f32,
    pub(super) screen: f32,
}

impl Source {
    pub(super) fn gradient(&self, image: &Image, i: usize, j: usize) -> Colour {
        let at = |k: usize| image.values[k.wrapping_add_signed(self.offset)];
        let Colour(l, a, b) = at(i) - at(j);
        let gradient = Colour(l * self.luma, a * self.chroma, b * self.chroma);
        // The votes contain little grain. Include the donor's high pass
        // (sample minus four-neighbour mean) in the screen term, without
        // boosting the jump across the boundary to real observations.
        if image.mask[j] == 0 {
            gradient
        } else {
            gradient * (1. + self.screen * 0.25)
        }
    }
}

impl Detail {
    fn measure(image: &Image, samples: &[usize], offset: isize) -> Self {
        let mut energy = Self::default();
        for &i in samples {
            let j = i.wrapping_add_signed(offset);
            let c = image.values[j];
            for (k, step) in [1, image.w].into_iter().enumerate() {
                let a = image.values[j - step];
                let b = image.values[j + step];
                let fine = c - (a + b) * 0.5;
                let coarse = (a - b) * 0.5;
                energy.0[k] += fine.0 * fine.0;
                energy.0[k + 2] += coarse.0 * coarse.0;
                energy.0[4] += fine.1 * fine.1 + fine.2 * fine.2;
                energy.0[5] += coarse.1 * coarse.1 + coarse.2 * coarse.2;
            }
        }
        Self(energy.0.map(|x| (x / samples.len() as f32).sqrt()))
    }

    fn distance(&self, other: &Self) -> f32 {
        self.0.iter().zip(other.0).map(|(a, b)| (a - b).powi(2)).sum()
    }
}

impl Image {
    pub(super) fn texture_source(&self, missing: &[usize]) -> Option<Source> {
        if missing.len() < 12 {
            return None;
        }
        let (w, h) = (self.w, self.h);
        let bounds = self.bounds(missing);
        // The gradient stencil must fit at every translated sample.
        let outer = bounds.grown(5, w, h);
        if outer.x0 == 0 || outer.y0 == 0 || outer.x1 == w || outer.y1 == h {
            return None;
        }

        let mut rim = Vec::new();
        let mut footprint = Vec::new();
        for y in outer.y0..outer.y1 {
            for x in outer.x0..outer.x1 {
                let i = y * w + x;
                if (y.saturating_sub(5)..=(y + 5).min(h - 1))
                    .any(|b| self.mask[b * w + x.saturating_sub(5)..=b * w + (x + 5).min(w - 1)].contains(&1))
                {
                    footprint.push(i);
                    if [i, i - 1, i + 1, i - w, i + w].iter().all(|&j| self.mask[j] == 0) {
                        rim.push(i);
                    }
                }
            }
        }
        if rim.len() < 16 {
            return None;
        }
        // A few large gradients in an otherwise smooth collar are a
        // contour, not grain. Transferring the energy of that contour into
        // the centre would break the line the patch solver just continued.
        let mut magnitude = 0.;
        let mut energy = 0.;
        let mut mean = Colour::default();
        for &i in &rim {
            let v = self.values[i];
            let g = (v - self.values[i - 1]).norm() + (v - self.values[i - w]).norm();
            magnitude += g.sqrt();
            energy += g;
            mean = mean + v;
        }
        let n = rim.len() as f32;
        if magnitude * magnitude < 0.55 * n * energy {
            return None;
        }
        let mean = mean * (1. / n);
        let variance = rim.iter().map(|&i| (self.values[i] - mean).norm()).sum::<f32>();
        let target = Detail::measure(self, &rim, 0);
        let power = target.distance(&Detail::default());
        if power < 1e-11 {
            return None;
        }

        let rim = thinned(rim, 64);
        let inside = thinned(missing.to_vec(), 64);
        let mut best = None;
        let mut limit = 6. * power;
        let mut try_at = |x: usize, y: usize| {
            let from = Rect { x0: x, y0: y, x1: x + outer.w(), y1: y + outer.h() };
            let offset = (y * w + x) as isize - (outer.y0 * w + outer.x0) as isize;
            // Allow a smooth shift in exposure or tint, not a different
            // contour. Check the inside against the current reconstruction
            // too, so the middle cannot import a new feature unseen on the rim.
            let mut sum = Colour::default();
            let mut error = 0.;
            let n = (rim.len() + inside.len()) as f32;
            for &i in rim.iter().chain(&inside) {
                let delta = self.values[i] - self.values[i.wrapping_add_signed(offset)];
                sum = sum + delta;
                error += delta.norm();
            }
            let cost = error / n - 0.85 * (sum * (1. / n)).norm();
            if cost >= limit {
                return;
            }
            let detail = Detail::measure(self, &inside, offset);
            let cost = cost + 14. * target.distance(&detail);
            // Two diagonal strokes can be clear of each other even though
            // their rectangles overlap. Check every donor pixel, not only
            // the sparse samples used to score the candidate.
            if cost < limit
                && (!from.meets(&bounds)
                    || footprint.iter().all(|&i| self.mask[i.wrapping_add_signed(offset)] == 0))
            {
                limit = cost;
                best = Some(offset);
            }
        };
        // Bound the search even on large RAWs. Fine texture need not be
        // in pixel-perfect register; the edge solver already handles that.
        let step = (w.max(h) / 80).max(1);
        for y in (0..=h - outer.h()).step_by(step) {
            for x in (0..=w - outer.w()).step_by(step) {
                try_at(x, y);
            }
        }
        let offset = best?;
        // Match the full patch, not just the sparse search grid. Limit the
        // correction so a contour on the rim cannot amplify smooth noise.
        let actual = Detail::measure(self, missing, offset);
        let gain = |r: std::ops::Range<usize>| {
            let norm = |d: &Detail| d.0[r.clone()].iter().map(|x| x * x).sum::<f32>().sqrt();
            ((norm(&target) + 1e-6) / (norm(&actual) + 1e-6)).clamp(0.8, 1.25)
        };
        // Strong changes over several pixels need a closer tie to the
        // predicted shapes; retain the donor's fine detail above that scale.
        let contrast = variance / energy.max(1e-12);
        let screen = 0.035 + 0.4 * ((contrast - 2.) / 6.).clamp(0., 1.);
        Some(Source { offset, luma: gain(0..4), chroma: gain(4..6), screen })
    }
}
