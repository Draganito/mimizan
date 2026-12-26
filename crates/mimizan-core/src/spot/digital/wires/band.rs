//! A broad, tapering line has no stable single-pixel peak to follow. Look
//! for an isolated band across a round gap, using the centre of mass of
//! its contrast on two concentric collars. Both ends must point along the
//! same chord. Only the inner collar supplies the transverse profiles.

use super::{Colour, Image};

#[derive(Clone, Copy)]
struct Sample {
    x: f32,
    y: f32,
    inner: bool,
    colour: Colour,
}

pub(super) fn bridge(image: &Image, missing: &[usize], curves: &mut [Option<(f32, Colour)>]) {
    let bounds = image.bounds(missing);
    let r = bounds.w().max(bounds.h()) as f32 * 0.5;
    if !(9.0..=48.).contains(&r) || (missing.len() as f32) < 2.8 * r * r {
        return;
    }
    let x = (bounds.x0 + bounds.x1 - 1) as f32 * 0.5;
    let y = (bounds.y0 + bounds.y1 - 1) as f32 * 0.5;
    let outer = bounds.grown(11, image.w, image.h);
    let mut collar = Vec::new();
    let mut values = Vec::new();
    for j in outer.y0..outer.y1 {
        for i in outer.x0..outer.x1 {
            let (u, v) = (i as f32 - x, j as f32 - y);
            let d = (u * u + v * v).sqrt() - r;
            if !(0.0..10.).contains(&d) {
                continue;
            }
            let k = j * image.w + i;
            if image.mask[k] != 0 {
                return;
            }
            let colour = image.values[k];
            collar.push(Sample { x: u, y: v, inner: d < 5., colour });
            values.push(colour.0);
        }
    }
    if values.len() < 100 {
        return;
    }
    values.sort_unstable_by(f32::total_cmp);
    let q = |p| values[values.len() * p / 100];
    let base = q(50);
    let bright = q(97) - base;
    let dark = q(3) - base;
    let peak = if bright > -dark { bright } else { dark };
    if peak.abs() < 0.045 || q(75) - q(25) > 0.3 * peak.abs() {
        return;
    }
    let weight = |p: &Sample| ((p.colour.0 - base) / peak - 0.42).max(0.);
    let Some(seed) = collar.iter().find(|p| p.inner && weight(p) > 0.4) else { return };
    let side = |p: &Sample| usize::from(seed.x * p.x + seed.y * p.y > 0.);
    let mut centres = [[(0., 0., 0.); 2]; 2];
    for p in &collar {
        let c = &mut centres[side(p)][usize::from(!p.inner)];
        let w = weight(p);
        c.0 += w * p.x;
        c.1 += w * p.y;
        c.2 += w;
    }
    for c in centres.iter_mut().flatten() {
        if c.2 < 4. {
            return;
        }
        c.0 /= c.2;
        c.1 /= c.2;
    }
    let [[a, left], [b, right]] = centres;
    let length = (b.0 - a.0).hypot(b.1 - a.1);
    if length < 1.8 * r {
        return;
    }
    let (dx, dy) = ((b.0 - a.0) / length, (b.1 - a.1) / length);
    let across = |u, v| (u - a.0) * dy - (v - a.1) * dx;
    let (l, h) = (across(left.0, left.1), across(right.0, right.1));
    // Extrapolating the mean tangent (measured over five pixels at
    // either end) must miss the other end by less than 2.5 pixels.
    if l.abs().max(h.abs()) > 1.5 || (l - h).abs() * length > 25. {
        return;
    }

    // Compare full profiles, not only their peaks. A second feature,
    // an abrupt change in width or an unrelated colour rules out the fit.
    let mut profiles = [[(Colour::default(), 0.); 15]; 2];
    for p in &collar {
        let d = across(p.x, p.y);
        if d.abs() > 6.5 && weight(p) > 0. {
            return;
        }
        if p.inner && d.abs() < 7.5 {
            let bin = &mut profiles[side(p)][(7. + d.round()) as usize];
            bin.0 = bin.0 + p.colour;
            bin.1 += 1.;
        }
    }
    for (v, n) in profiles.iter_mut().flatten() {
        if *n < 2. {
            return;
        }
        *v = *v * (1. / *n);
    }
    let mismatch: f32 = profiles[0].iter().zip(profiles[1]).map(|(a, b)| (a.0 - b.0).norm()).sum();
    if mismatch > 3. * peak * peak
        || profiles.iter().any(|row| row[6..=8].iter().any(|(v, _)| (v.0 - base) / peak < 0.55))
    {
        return;
    }
    for (&i, curve) in missing.iter().zip(curves) {
        let (u, v) = ((i % image.w) as f32 - x, (i / image.w) as f32 - y);
        let d = across(u, v);
        if d.abs() >= 7. {
            continue;
        }
        let t = (((u - a.0) * dx + (v - a.1) * dy) / length).clamp(0., 1.);
        let sample = |row: &[(Colour, f32); 15]| {
            let j = ((7. + d) as usize).min(13);
            row[j].0 + (row[j + 1].0 - row[j].0) * (7. + d - j as f32)
        };
        *curve = Some((length, sample(&profiles[0]) * (1. - t) + sample(&profiles[1]) * t));
    }
}
