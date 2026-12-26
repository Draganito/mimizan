//! A compact mark on a photographed negative, in transmission before the
//! mix. Fit its extent independently of the hand, but never extend the
//! write mask beyond the hand. The fit always reads the unspotted scan.

use super::{
    digital, heal_step, Change, Film, Frame, Laid, Medium, Painted, Patch, Rect, Region, Spot, Spotted, Step,
    Work, CLEAR,
};

mod contour;
mod contrast;
mod density;
mod math;
mod reconstruct;
mod target;

#[derive(Clone, Copy, Debug)]
struct Pixel {
    x: i32,
    y: i32,
    value: [f64; 3],
}

struct Source<'a> {
    width: i32,
    height: i32,
    area: Rect,
    planes: &'a [Vec<f64>],
}

impl Source<'_> {
    fn tile(&self, x: i32, y: i32) -> [Vec<f64>; 3] {
        // Reflect about the outermost sample, not about the crop boundary.
        let reflect = |i: i32, len: i32| {
            if len == 1 {
                return 0;
            }
            let period = 2 * (len - 1);
            let k = i.rem_euclid(period);
            k.min(period - k) as usize
        };
        let mut tile = std::array::from_fn(|_| vec![0.; 96 * 96]);
        for j in 0..96 {
            let row = (reflect(y + j - 48, self.height) - self.area.y0) * self.area.w();
            for i in 0..96 {
                let k = row + reflect(x + i - 48, self.width) - self.area.x0;
                for (out, plane) in tile.iter_mut().zip(self.planes) {
                    out[(j * 96 + i) as usize] = plane[k];
                }
            }
        }
        tile
    }
}

pub(super) fn changed(patch: &Patch, x: usize, y: usize) -> bool {
    patch
        .region
        .index(x, y)
        .is_some_and(|k| patch.under.iter().zip(&patch.over).any(|(a, b)| a[k].to_bits() != b[k].to_bits()))
}

pub(super) struct Click<'a> {
    pub(super) frame: &'a Frame,
    pub(super) painted: &'a Painted,
    pub(super) point: (i32, i32),
    pub(super) diameter: f64,
}

impl Click<'_> {
    /// `None` requests the density-only estimate used as a second
    /// candidate by 28C, before the opaque-speck test was introduced.
    pub(super) fn heal(
        &self,
        work: &mut Work,
        on: &[Patch],
        previous: &[&Patch],
        medium: Option<Medium>,
    ) -> Spotted {
        let (x, y) = self.point;
        // 48 for the analysis tile + the peak search, alternative centre
        // and final anchor. Keep the full frame's coordinate system.
        let area = self.painted.rect.grown(80, work.w, work.h);
        let same = |p: &Patch| p.spots.len() == 1 && self.frame.click(&p.spots[0]) == Some(self.point);
        let original: Vec<_> = on.iter().filter(|p| p.region.bound.meets(&area)).collect();
        let planes: Vec<_> =
            (0..work.planes()).map(|i| Work::original(work.film, &original, i, &area)).collect();
        let source = Source { width: work.w as i32, height: work.h as i32, area, planes: &planes };
        let fit = std::cell::LazyCell::new(|| target::propose(&source, x, y, self.diameter));
        if let Some((medium, mut mask)) =
            medium.and_then(|m| self.opaque(&source, m, || fit.as_deref()).map(|mask| (m, mask)))
        {
            // A neighbouring repair remains owned by its first click.
            for j in mask.rect.y0..mask.rect.y1 {
                for i in mask.rect.x0..mask.rect.x1 {
                    if previous.iter().any(|p| !same(p) && changed(p, i, j)) {
                        mask.set(i, j, CLEAR);
                    }
                }
            }
            return digital::heal(work, &mask, digital::padding(self.diameter / 2.), medium);
        }
        let Some(pixels) = fit.as_ref() else { return Spotted::default() };
        let mut count = 0;
        for pixel in pixels {
            let (i, j) = (pixel.x as usize, pixel.y as usize);
            if self.painted.at(i, j) == CLEAR || !pixel.value.iter().all(|v| v.is_finite()) {
                continue;
            }
            // Ownership is per changed pixel, never the bounding box or
            // the whole ring. This leaves the weaker neighbour editable.
            if previous.iter().any(|p| changed(p, i, j) && !same(p)) {
                continue;
            }
            for (plane, value) in pixel.value.into_iter().take(work.planes()).enumerate() {
                work.set(plane, i, j, value);
            }
            count += 1;
        }
        Spotted { moved: usize::from(count > 0), closed: 0, pixels: count }
    }

    // An opaque speck hides the grain itself. Estimate the background on
    // clear film outside the brush, then grow only the connected peak at
    // the click. A weak shadow or an ambiguous contour is left to the
    // density fit, which can retain the actual grain under the shadow.
    fn opaque<'a>(
        &self,
        source: &Source<'_>,
        medium: Medium,
        fit: impl FnOnce() -> Option<&'a [Pixel]>,
    ) -> Option<Painted> {
        let (cx, cy) = self.point;
        let r = self.diameter * 0.5;
        let density = |x: i32, y: i32| {
            let i = (y as usize - source.area.y0) * source.area.w() + x as usize - source.area.x0;
            -source.planes[0][i].max(super::FLOOR).ln()
        };
        let mut ring = Vec::new();
        let reach = r.ceil() as i32 + 4;
        for y in (cy - reach).max(0)..=(cy + reach).min(source.height - 1) {
            for x in (cx - reach).max(0)..=(cx + reach).min(source.width - 1) {
                let d = f64::from(x - cx).hypot(f64::from(y - cy));
                if d > r && d <= r + 4. {
                    ring.push(density(x, y));
                }
            }
        }
        if ring.len() < 16 || !ring.iter().all(|v| v.is_finite()) {
            return None;
        }
        let base = math::median(&ring);
        let spread = math::robust(&ring);
        let peak = density(cx, cy) - base;
        // Both sides of a real edge may be present on the rim. In that
        // case test against its extreme instead of treating it as noise.
        let side = math::percentile(&ring, if peak > 0. { 97. } else { 3. });
        let silver_shadow = medium == Medium::Film && peak > 0.;
        let strong = peak.abs() >= 0.35 && peak.abs() >= (side - base).abs() + 0.15;
        let distinct = peak >= (4. * spread).max(0.15) && peak >= side - base + 0.06;
        if !peak.is_finite() || !(strong || silver_shadow && distinct) {
            return None;
        }
        let mut mask = self.painted.clone();
        mask.state.fill(CLEAR);
        // An isolated bad scan sample has no shoulder. Confirm the jump
        // in every direction and leave even the immediate neighbours alone.
        let isolated = (cy - 1..=cy + 1).all(|y| {
            (cx - 1..=cx + 1).all(|x| {
                (x, y) == (cx, cy)
                    || (x >= 0
                        && y >= 0
                        && x < source.width
                        && y < source.height
                        && (peak + base - density(x, y)) * peak.signum() > 0.25)
            })
        });
        if strong && isolated {
            mask.set(cx as usize, cy as usize, super::PENDING);
            return Some(mask);
        }
        // Silver grain can survive a surprisingly strong dust shadow.
        // Only replace it under a dense plateau or if the fit leaves
        // a visible core. Missing emulsion is not a shadow.
        let mut stack = vec![(cx, cy)];
        let mut core = 0;
        let mut plateau = 0;
        let limit = (4. * spread).max(0.04);
        let mut left = 0;
        let threshold = (1.8 * spread).clamp(0.035, 0.4 * peak.abs());
        while let Some((x, y)) = stack.pop() {
            let (i, j) = (x as usize, y as usize);
            if self.painted.at(i, j) == CLEAR || mask.at(i, j) != CLEAR {
                continue;
            }
            let v = (density(x, y) - base) * peak.signum();
            if v < threshold {
                continue;
            }
            core += usize::from(v > 0.5 * peak.abs());
            left += usize::from(v > (0.5 * peak.abs()).max(limit));
            plateau += usize::from(v > 0.85 * peak.abs());
            mask.set(i, j, super::PENDING);
            stack.extend([(x - 1, y), (x + 1, y), (x, y - 1), (x, y + 1)]);
        }
        if core < 4 {
            return None;
        }
        if silver_shadow && !(strong && peak >= 1.3 && plateau * 3 >= core) {
            // A rounded or irregular shadow can leave a conspicuous white
            // core even after fitting. Check the proposed samples before
            // writing any of them. Keep a successful fit (and its grain).
            if !distinct {
                return None;
            }
            for p in fit()? {
                if mask.at(p.x as usize, p.y as usize) != CLEAR
                    && density(p.x, p.y) - base > (0.5 * peak).max(limit)
                    && -p.value[0].max(super::FLOOR).ln() <= base + limit
                {
                    left -= 1;
                }
            }
            if left < 4 || left * 8 < core {
                return None;
            }
        }
        // Include the partially covered pixel at the shoulder of the dust.
        let rect = mask.rect;
        let core = mask.clone();
        for y in rect.y0..rect.y1 {
            for x in rect.x0..rect.x1 {
                if self.painted.at(x, y) != CLEAR
                    && core.at(x, y) == CLEAR
                    && (y.saturating_sub(1)..=y + 1)
                        .any(|b| (x.saturating_sub(1)..=x + 1).any(|a| core.at(a, b) != CLEAR))
                {
                    mask.set(x, y, super::PENDING);
                }
            }
        }
        Some(mask)
    }
}

/// `change` already contains the edits to the legacy grouped prefix and
/// removes the entire previous ordered suffix. If that prefix is intact,
/// keep the common strokes too: no refitting while the user keeps painting.
pub(super) fn append(
    medium: Medium,
    film: &Film,
    on: &[Patch],
    spots: &[Spot],
    frame: &Frame,
    change: &mut Change,
) {
    let first = on.iter().position(|p| p.ordered).unwrap_or(on.len());
    let reuse = change.on.is_empty() && change.off.first().is_none_or(|&i| i >= first);
    let mut keep = first;
    let mut removed = vec![false; on.len()];
    for &i in &change.off {
        removed[i] = true;
    }
    for spot in spots {
        if reuse
            && change.on.is_empty()
            && on.get(keep).is_some_and(|p| {
                p.medium == medium
                    && p.frame == frame.key()
                    && p.under.len() == film.planes.len()
                    && p.spots == std::slice::from_ref(spot)
            })
        {
            removed[keep] = false;
            keep += 1;
            continue;
        }
        let laid = Laid::of(spot, frame);
        let Some(mut painted) = Painted::of(&laid.path, laid.r, frame.w, frame.h) else { continue };
        let d = 2. * laid.r;
        let adaptive = super::lab28::Click::new(spot, frame, laid.r);
        // The window starts at 24 px. Fit that circle with the widest
        // calibrated model, never extrapolate. Allow for the round trip
        // through the normalised recipe unit at both ends of the range.
        let point = frame
            .click(spot)
            .filter(|_| (spot.ordered || spot.adaptive) && (4.5 - 1e-10..=24. + 1e-10).contains(&d));
        let bound = laid.bound.unwrap_or(painted.rect);
        let area = bound.grown(laid.reach.max(80), frame.w, frame.h);
        let mut under = Vec::new();
        let mut previous = Vec::new();
        for (p, &off) in on.iter().zip(&removed) {
            if p.region.bound.meets(&area) {
                if off {
                    under.push(p)
                } else {
                    previous.push(p)
                }
            }
        }
        let over: Vec<_> = change.on.iter().filter(|p| p.region.bound.meets(&area)).collect();
        previous.extend_from_slice(&over);
        let colour = medium == Medium::ColourFilm && film.planes.len() == 3;
        let region = if point.is_some() || colour || (spot.adaptive && spot.points.len() == 1) {
            painted.region()
        } else {
            Region::of(&laid.near).expect("painted stroke has a window")
        };
        let mut work = Work::new(film, under, over, region);
        let was = work.data.clone();
        let did = if let Some(click) = adaptive {
            click.heal(&mut work, on, &previous, medium)
        } else if let Some(point) = point {
            Click { frame, painted: &painted, point, diameter: d.clamp(4.5, 23.5) }.heal(
                &mut work,
                on,
                &previous,
                Some(medium),
            )
        } else if colour {
            digital::heal(&mut work, &painted, digital::padding(laid.r), medium)
        } else {
            // Scratches and broad marks still use the original film donor
            // and seam. A seam must not spill into a previous correction.
            let mut did = Spotted::default();
            let mut looked = Vec::new();
            for &(x, y) in &laid.stops {
                match heal_step(&mut work, x, y, laid.rh, &mut painted, &[], &[], &[], &mut looked) {
                    Step::Nothing => {}
                    Step::Moved(n) => {
                        did.moved += 1;
                        did.pixels += n;
                    }
                    Step::Closed(n) => {
                        did.closed += 1;
                        did.pixels += n;
                    }
                }
            }
            for p in previous {
                work.region.each(&p.region.bound, |y, left, right, at| {
                    for x in left..right {
                        if painted.at(x, y) == CLEAR && changed(p, x, y) {
                            let i = at + x - left;
                            for (a, b) in work.data.iter_mut().zip(&was) {
                                a[i] = b[i];
                            }
                        }
                    }
                });
            }
            did
        };
        change.on.push(Patch {
            medium,
            ordered: true,
            frame: frame.key(),
            spots: vec![spot.clone()],
            beside: Vec::new(),
            looked: Vec::new(),
            region: work.region,
            under: was,
            over: work.data,
            did,
        });
    }
    change.off.retain(|&i| removed[i]);
}
