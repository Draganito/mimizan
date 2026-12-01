//! Where RawTherapee's X-Trans picture lies in the raw, and the frame both
//! panes show.
//!
//! RawTherapee demosaics the rectangle LibRaw hands it and then drops
//! [`XTRANS_BORDER`] pixels on every side. That rectangle is not the
//! file's own crop and it is not our frame: on some bodies it is smaller
//! than ours on one side and larger on the other. Both panes are cut to
//! what the two have in common, so a pixel on the left is the same
//! photosite on the right.

use crate::ours::{load_image, Depth};
use crate::plate::Crop;
use std::path::Path;

/// The border the X-Trans profile names. RawTherapee drops this many
/// pixels on every side of LibRaw's picture.
pub(crate) const XTRANS_BORDER: usize = 7;

/// An X-Trans file as the two programs frame it, in raw pixels.
#[derive(Clone)]
pub(crate) struct Place {
    /// The whole mosaic, width and height.
    raw: (usize, usize),
    /// The body, as the decoder names it.
    model: String,
    /// The crop the file states.
    file: Crop,
    /// The frame this program's X-Trans demosaics develop.
    frame: Crop,
}

/// A rectangle that may run past the mosaic: RawTherapee's does on a
/// cropped 16:9 file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Rect {
    x: usize,
    y: usize,
    w: usize,
    h: usize,
}

impl Rect {
    /// Less `border` on every side.
    fn inset(self, border: usize) -> Rect {
        Rect {
            x: self.x + border,
            y: self.y + border,
            w: self.w.saturating_sub(border * 2),
            h: self.h.saturating_sub(border * 2),
        }
    }
}

impl Place {
    /// The place of the file at `raw`, from its head alone.
    pub(crate) fn read(raw: &Path) -> Option<Place> {
        Place::of(&load_image(raw, Depth::Header).ok()?)
    }

    pub(crate) fn of(img: &rawler::RawImage) -> Option<Place> {
        let frame = mimizan_lab_xtrans::convert::frame_of(img).ok()?;
        let file =
            img.crop_area.or(img.active_area).map_or(Crop { x: 0, y: 0, w: img.width, h: img.height }, |r| {
                Crop { x: r.p.x, y: r.p.y, w: r.d.w, h: r.d.h }
            });
        Some(Place {
            raw: (img.width, img.height),
            model: img.clean_model.clone(),
            file,
            frame: Crop { x: frame.x, y: frame.y, w: frame.width, h: frame.height },
        })
    }

    /// The frame both panes show: ours, as far as RawTherapee's picture
    /// has it too. Ours whole on a body that was not measured.
    pub(crate) fn shared(&self) -> Crop {
        let Some(theirs) = fuji_picture(self.raw, &self.model).map(|p| p.inset(XTRANS_BORDER)) else {
            return self.frame;
        };
        common(self.frame, theirs).unwrap_or(self.frame)
    }

    /// The shared frame in the coordinates of RawTherapee's picture, which
    /// measures `out` before it is turned. `None` when that picture is not
    /// one this program can place: the pane is then shown as it came.
    pub(crate) fn in_rawtherapee(&self, out: (usize, usize)) -> Option<Crop> {
        let shared = self.shared();
        let (ox, oy) = self.origin(out)?;
        let x = shared.x.checked_sub(ox)?;
        let y = shared.y.checked_sub(oy)?;
        if shared.w == 0 || shared.h == 0 || x + shared.w > out.0 || y + shared.h > out.1 {
            return None;
        }
        Some(Crop { x, y, w: shared.w, h: shared.h })
    }

    /// RawTherapee's top left, in raw pixels, when its picture measures
    /// `out`. The measured picture comes first. A body that was not
    /// measured is tried as the file's crop and as the whole mosaic, with
    /// the border and without.
    fn origin(&self, out: (usize, usize)) -> Option<(usize, usize)> {
        let file = Rect { x: self.file.x, y: self.file.y, w: self.file.w, h: self.file.h };
        let whole = Rect { x: 0, y: 0, w: self.raw.0, h: self.raw.1 };
        let fuji = fuji_picture(self.raw, &self.model);
        let candidates = [
            fuji.map(|p| p.inset(XTRANS_BORDER)),
            Some(file.inset(XTRANS_BORDER)),
            Some(whole.inset(XTRANS_BORDER)),
            Some(file),
            Some(whole),
            fuji,
        ];
        candidates.into_iter().flatten().find(|r| (r.w, r.h) == out).map(|r| (r.x, r.y))
    }
}

/// What two rectangles have in common.
fn common(ours: Crop, theirs: Rect) -> Option<Crop> {
    let x = ours.x.max(theirs.x);
    let y = ours.y.max(theirs.y);
    let right = (ours.x + ours.w).min(theirs.x + theirs.w);
    let bottom = (ours.y + ours.h).min(theirs.y + theirs.h);
    (right > x && bottom > y).then(|| Crop { x, y, w: right - x, h: bottom - y })
}

/// The picture RawTherapee 5.11 takes from LibRaw for a Fuji mosaic of
/// this size, `(left, top, width, height)` in raw pixels, before the
/// border. Every line was measured: this program's one-pass picture was
/// laid on RawTherapee's and moved until the two were the same picture.
///
/// LibRaw centres its picture in the mosaic, and RawTherapee's own crop
/// for the body can only make that smaller. So the 40-megapixel picture
/// starts at column 60, where the file's crop starts at 12, and it runs 65
/// columns past the end of ours.
fn fuji_picture(raw: (usize, usize), model: &str) -> Option<Rect> {
    let rect = |x, y, w, h| Some(Rect { x, y, w, h });
    match raw {
        // X20, X30, XQ1, XQ2.
        (4096, 3012) => rect(0, 0, 4032, 3012),
        // X-Pro1, X-E1.
        (5120, 3288) => rect(0, 0, 4952, 3288),
        // X100S, X100T, X-T1, X-T10, X-E2, X-E2S, X70. The file's picture
        // is 4936 wide and starts at column 4. LibRaw keeps 4934 and
        // starts at column 6, so the right edge stays put.
        (4992, 3296) => rect(6, 0, 4934, 3296),
        // X-Pro2, X-T2, X-T20, X-E3, X100F, X-H1: uncompressed, then
        // compressed, which has six more rows above the same picture.
        (6160, 4032) => rect(0, 0, 6032, 4026),
        (6048, 4038) => rect(0, 6, 6032, 4026),
        // X-E4. RawTherapee's crop for this body ends 44 rows early.
        (6384, 4182) if model.contains("X-E4") => rect(0, 6, 6246, 4126),
        // X-T3, X-T30, X-T30 II, X-Pro3, X100V, X-T4, X-S10.
        (6384, 4182) => rect(0, 6, 6246, 4170),
        // X-H2S, then X-S20, X-M5 and X-T30 III.
        (6336, 4188 | 4182) => rect(0, 6, 6264, 4176),
        // X-M5 at 16:9. RawTherapee still writes the 3:2 picture, and
        // what lies under the mosaic's last row is not the photograph.
        (6336, 3348) => rect(0, 6, 6264, 4176),
        // X-T5, X-H2, X-T50, X-E5, X100VI.
        (7872, 5196) => rect(60, 6, 7752, 5184),
        // X-T5 at 16:9.
        (7872, 4044) => rect(0, 0, 7752, 4044),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn place(raw: (usize, usize), model: &str, file: (usize, usize, usize, usize), frame: Crop) -> Place {
        Place { raw, model: model.into(), file: Crop { x: file.0, y: file.1, w: file.2, h: file.3 }, frame }
    }

    fn rect(c: Crop) -> (usize, usize, usize, usize) {
        (c.x, c.y, c.w, c.h)
    }

    /// RawTherapee's X-Trans picture is not the raw, and not our frame.
    /// The frame is placed where that picture was measured to start.
    #[test]
    fn the_xtrans_frame_sits_where_rawtherapee_starts() {
        let frame = Crop { x: 26, y: 18, w: 4894, h: 3262 };
        // X100T. 4920×3282, and the frame is at (13, 11), not at (26, 18).
        let x100t = place((4992, 3296), "X100T", (24, 16, 4896, 3264), frame);
        assert_eq!(rect(x100t.shared()), (26, 18, 4894, 3262), "RawTherapee has all of it");
        assert_eq!(rect(x100t.in_rawtherapee((4920, 3282)).unwrap()), (13, 11, 4894, 3262));
        // X-T20, one sensor in two files. The compressed one has six more
        // rows above the picture, and our frame starts five lower in it.
        let frame = Crop { x: 17, y: 18, w: 5998, h: 3997 };
        let plain = place((6160, 4032), "X-T20", (16, 16, 6000, 4000), frame);
        assert_eq!(rect(plain.in_rawtherapee((6018, 4012)).unwrap()), (10, 11, 5998, 3997));
        let frame = Crop { x: 17, y: 23, w: 5998, h: 3997 };
        let packed = place((6048, 4038), "X-T20", (16, 21, 6000, 4000), frame);
        assert_eq!(rect(packed.in_rawtherapee((6018, 4012)).unwrap()), (10, 10, 5998, 3997));
        // X30 and X-Pro1.
        let frame = Crop { x: 16, y: 7, w: 4000, h: 2998 };
        let x30 = place((4096, 3012), "X30", (16, 6, 4000, 3000), frame);
        assert_eq!(rect(x30.in_rawtherapee((4018, 2998)).unwrap()), (9, 0, 4000, 2998));
        let frame = Crop { x: 29, y: 14, w: 4894, h: 3262 };
        let xpro1 = place((5120, 3288), "X-Pro1", (28, 12, 4896, 3264), frame);
        assert_eq!(rect(xpro1.in_rawtherapee((4938, 3274)).unwrap()), (22, 7, 4894, 3262));
        // X-H2S and X-S20: one picture in two mosaics.
        let frame = Crop { x: 14, y: 14, w: 6238, h: 4159 };
        let xh2s = place((6336, 4188), "X-H2S", (12, 13, 6240, 4160), frame);
        assert_eq!(rect(xh2s.in_rawtherapee((6250, 4162)).unwrap()), (7, 1, 6238, 4159));
        let frame = Crop { x: 8, y: 14, w: 6238, h: 4159 };
        let xs20 = place((6336, 4182), "X-S20", (6, 13, 6240, 4160), frame);
        assert_eq!(rect(xs20.in_rawtherapee((6250, 4162)).unwrap()), (1, 1, 6238, 4159));
        // X-T5 at 16:9: the frame lies well inside.
        let frame = Crop { x: 878, y: 23, w: 5998, h: 3997 };
        let wide = place((7872, 4044), "X-T5", (876, 21, 6000, 4000), frame);
        assert_eq!(rect(wide.in_rawtherapee((7738, 4030)).unwrap()), (871, 16, 5998, 3997));
    }

    /// Where RawTherapee's picture ends before ours, or starts after it,
    /// both panes show what the two have in common.
    #[test]
    fn a_frame_rawtherapee_has_only_part_of_is_cut_for_both_panes() {
        // X-T3. Ours runs six columns and three rows past RawTherapee's.
        let frame = Crop { x: 8, y: 14, w: 6238, h: 4159 };
        let xt3 = place((6384, 4182), "X-T3", (6, 13, 6240, 4160), frame);
        assert_eq!(rect(xt3.shared()), (8, 14, 6231, 4155));
        assert_eq!(rect(xt3.in_rawtherapee((6232, 4156)).unwrap()), (1, 1, 6231, 4155));
        // X-E4. The same mosaic, and RawTherapee's picture ends earlier.
        let xe4 = place((6384, 4182), "X-E4", (6, 13, 6240, 4160), frame);
        assert_eq!(rect(xe4.shared()), (8, 14, 6231, 4111));
        assert_eq!(rect(xe4.in_rawtherapee((6232, 4112)).unwrap()), (1, 1, 6231, 4111));
        // X-T5. RawTherapee starts 53 columns into our frame.
        let frame = Crop { x: 14, y: 23, w: 7726, h: 5149 };
        let xt5 = place((7872, 5196), "X-T5", (12, 21, 7728, 5152), frame);
        assert_eq!(rect(xt5.shared()), (67, 23, 7673, 5149));
        assert_eq!(rect(xt5.in_rawtherapee((7738, 5170)).unwrap()), (0, 10, 7673, 5149));
        // X-M5 at 16:9. RawTherapee starts two rows into our frame.
        let frame = Crop { x: 632, y: 11, w: 4990, h: 3325 };
        let xm5 = place((6336, 3348), "X-M5", (630, 10, 4992, 3328), frame);
        assert_eq!(rect(xm5.shared()), (632, 13, 4990, 3323));
        assert_eq!(rect(xm5.in_rawtherapee((6250, 4162)).unwrap()), (625, 0, 4990, 3323));
    }

    /// A body that was not measured keeps its whole frame, and is placed
    /// only when RawTherapee's picture is the file's crop or the mosaic.
    #[test]
    fn an_unmeasured_body_is_placed_by_its_crop_or_not_at_all() {
        let frame = Crop { x: 12, y: 10, w: 80, h: 60 };
        let body = place((120, 90), "X-Next", (10, 8, 84, 64), frame);
        assert_eq!(rect(body.shared()), (12, 10, 80, 60));
        // The file's crop less the border starts at (17, 15).
        assert!(body.in_rawtherapee((70, 50)).is_none(), "the frame does not fit in it");
        // The whole mosaic less the border starts at (7, 7).
        assert_eq!(rect(body.in_rawtherapee((106, 76)).unwrap()), (5, 3, 80, 60));
        assert_eq!(rect(body.in_rawtherapee((84, 64)).unwrap()), (2, 2, 80, 60));
        assert!(body.in_rawtherapee((10, 10)).is_none());
        // A measured body whose picture another RawTherapee made otherwise.
        let frame = Crop { x: 8, y: 14, w: 6238, h: 4159 };
        let xt3 = place((6384, 4182), "X-T3", (6, 13, 6240, 4160), frame);
        assert!(xt3.in_rawtherapee((6000, 4000)).is_none());
    }
}
