//! How far the two panes are apart, as numbers.
//!
//! Both panes are 8-bit pictures of one frame. Two programs seldom take the
//! same white for a camera, so one picture is the other a few percent
//! brighter. That factor is measured first and taken out. What is left is
//! what the two demosaics did differently.

use crate::picture::Picture;
use mimizan_core::kodak::{srgb_decode, srgb_encode};

/// A pixel counts as apart from this many steps of 255. Each pane was
/// rounded on its own and the brightness between them is taken out
/// afterwards, so two pictures of the same demosaic are up to two apart.
const APART: f64 = 2.0;

/// A channel is read for the brightness where both panes are well inside
/// the picture's range: a clipped value says nothing of the light behind it.
const INSIDE: std::ops::RangeInclusive<u8> = 8..=247;

/// The distance between two pictures of one frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Difference {
    /// The right pane's light over the left's.
    pub(crate) gain: f64,
    /// The mean distance of a channel, in steps of 255, the gain taken out.
    pub(crate) mean: f64,
    /// The share of the pixels with a channel more than [`APART`] apart.
    pub(crate) apart: f64,
    /// The largest distance of a channel, and the pixel it is at.
    pub(crate) largest: f64,
    pub(crate) at: (usize, usize),
}

/// What measuring the right pane against the left gave.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Measured {
    Apart(Difference),
    /// The panes are not one frame. Each is `(width, height)`.
    Frames {
        left: (usize, usize),
        right: (usize, usize),
    },
}

pub(crate) fn measure(left: &Picture, right: &Picture) -> Measured {
    let frames = Measured::Frames { left: (left.width, left.height), right: (right.width, right.height) };
    let pixels = left.width * left.height;
    if (left.width, left.height) != (right.width, right.height)
        || pixels == 0
        || left.rgba.len() != pixels * 4
        || right.rgba.len() != pixels * 4
    {
        return frames;
    }
    let linear: Vec<f64> = (0..=255u8).map(|v| srgb_decode(f64::from(v) / 255.0)).collect();
    let gain = gain_of(left, right, &linear);
    // What the right pane shows where the left shows `v`, were the gain all
    // that lies between them.
    let expected: Vec<f64> = linear.iter().map(|v| srgb_encode((v * gain).min(1.0)) * 255.0).collect();
    let mut sum = 0.0;
    let mut apart = 0usize;
    let mut largest = 0.0;
    let mut at = (0, 0);
    for (i, (l, r)) in left.rgba.as_chunks::<4>().0.iter().zip(right.rgba.as_chunks::<4>().0).enumerate() {
        let mut worst = 0.0f64;
        for c in 0..3 {
            let distance = expected[usize::from(l[c])] - f64::from(r[c]);
            // A clipped left value is that much light or more: a brighter
            // right pane is not a difference there.
            let distance = if l[c] == 255 { distance.max(0.0) } else { distance.abs() };
            sum += distance;
            worst = worst.max(distance);
        }
        apart += usize::from(worst > APART);
        if worst > largest {
            largest = worst;
            at = (i % left.width, i / left.width);
        }
    }
    Measured::Apart(Difference {
        gain,
        mean: sum / (pixels * 3) as f64,
        apart: apart as f64 / pixels as f64,
        largest,
        at,
    })
}

/// The right pane's light over the left's: the sums of the linear values
/// of every channel both panes hold well inside the range. 1 where the
/// panes have no such channel.
fn gain_of(left: &Picture, right: &Picture, linear: &[f64]) -> f64 {
    let (mut ours, mut theirs) = (0.0, 0.0);
    for (l, r) in left.rgba.as_chunks::<4>().0.iter().zip(right.rgba.as_chunks::<4>().0) {
        for c in 0..3 {
            if INSIDE.contains(&l[c]) && INSIDE.contains(&r[c]) {
                ours += linear[usize::from(l[c])];
                theirs += linear[usize::from(r[c])];
            }
        }
    }
    if ours > 0.0 && theirs > 0.0 {
        theirs / ours
    } else {
        1.0
    }
}

impl Measured {
    /// The line under the status.
    pub(crate) fn say(&self) -> String {
        match self {
            Measured::Frames { left, right } => format!(
                "The panes are not one frame, {}×{} beside {}×{}. Their difference is not measured.",
                left.0, left.1, right.0, right.1
            ),
            Measured::Apart(d) => format!("{} {}", d.brightness(), d.distance()),
        }
    }
}

impl Difference {
    fn brightness(&self) -> String {
        let percent = (self.gain - 1.0) * 100.0;
        if percent.abs() < 0.05 {
            "The panes are equally bright.".into()
        } else if percent > 0.0 {
            format!("The right pane is {percent:.1} % brighter.")
        } else {
            format!("The right pane is {:.1} % darker.", -percent)
        }
    }

    fn distance(&self) -> String {
        if self.largest <= APART {
            return format!(
                "Beyond that no pixel is more than {APART:.0} of 255 apart, which is rounding: mean {:.2}.",
                self.mean
            );
        }
        format!(
            "Beyond that: mean {:.2} of 255, {} of the pixels more than {APART:.0} apart, the largest {:.0} at {}, {}.",
            self.mean,
            share(self.apart),
            self.largest,
            self.at.0,
            self.at.1
        )
    }
}

/// A share as a percentage, with the digits a small one needs.
fn share(part: f64) -> String {
    let percent = part * 100.0;
    if percent >= 0.1 {
        format!("{percent:.1} %")
    } else if percent >= 0.0005 {
        format!("{percent:.3} %")
    } else {
        "under 0.001 %".into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A picture of `width` × `height` whose pixel at `(x, y)` is `at(x, y)`.
    fn picture(width: usize, height: usize, at: impl Fn(usize, usize) -> [u8; 3]) -> Picture {
        let mut rgba = Vec::with_capacity(width * height * 4);
        for y in 0..height {
            for x in 0..width {
                let [r, g, b] = at(x, y);
                rgba.extend_from_slice(&[r, g, b, 255]);
            }
        }
        Picture { width, height, rgba }
    }

    fn byte(linear: f64) -> u8 {
        (srgb_encode(linear.clamp(0.0, 1.0)) * 255.0).round() as u8
    }

    /// Linear light that differs from pixel to pixel and from channel to
    /// channel, between black and `top`.
    fn scene(x: usize, y: usize, top: f64) -> [f64; 3] {
        [0, 1, 2].map(|c| ((x * 7 + y * 13 + c * 29) % 97) as f64 / 96.0 * top)
    }

    fn apart(measured: Measured) -> Difference {
        match measured {
            Measured::Apart(d) => d,
            Measured::Frames { .. } => panic!("the frames are the same"),
        }
    }

    #[test]
    fn a_picture_is_no_distance_from_itself() {
        let one = picture(64, 48, |x, y| scene(x, y, 1.2).map(byte));
        let d = apart(measure(&one, &one));
        assert_eq!((d.gain, d.apart), (1.0, 0.0));
        assert!(d.mean < 1e-9 && d.largest < 1e-9, "{d:?}");
        assert_eq!(
            Measured::Apart(d).say(),
            "The panes are equally bright. Beyond that no pixel is more than 2 of 255 apart, which is rounding: mean 0.00."
        );
    }

    /// The same light, the right pane 3.2 % darker and each pane rounded on
    /// its own: the brightness is found, and what is left is rounding.
    /// Without the gain taken out the two would be up to 4 steps apart.
    #[test]
    fn a_darker_pane_of_the_same_light_is_only_darker() {
        let left = picture(200, 150, |x, y| scene(x, y, 1.2).map(byte));
        let right = picture(200, 150, |x, y| scene(x, y, 1.2).map(|v| byte(v * 0.968)));
        let plain = left.rgba.iter().zip(&right.rgba).map(|(l, r)| l.abs_diff(*r)).max().unwrap();
        assert!(plain >= 4, "{plain}");
        let d = apart(measure(&left, &right));
        assert!((d.gain - 0.968).abs() < 0.002, "{}", d.gain);
        assert!(d.largest <= APART, "{}", d.largest);
        assert_eq!(d.apart, 0.0);
        assert!(d.mean < 0.6, "{}", d.mean);
        let said = Measured::Apart(d).say();
        assert!(
            said.starts_with("The right pane is 3.2 % darker. Beyond that no pixel is more than 2"),
            "{said}"
        );
        let d = apart(measure(&right, &left));
        assert!((d.gain - 1.0 / 0.968).abs() < 0.002, "{}", d.gain);
        assert!(d.largest <= APART, "{}", d.largest);
        assert!(Measured::Apart(d).say().starts_with("The right pane is 3.3 % brighter."));
    }

    /// One pixel the right pane renders another way is counted, measured
    /// and found, whatever the brightness between the panes.
    #[test]
    fn a_pixel_the_other_demosaic_made_differently_is_found() {
        let left = picture(100, 80, |x, y| scene(x, y, 0.9).map(byte));
        let right = picture(100, 80, |x, y| {
            let mut px = scene(x, y, 0.9).map(|v| byte(v * 1.02));
            if (x, y) == (37, 61) {
                px[2] = px[2].saturating_add(90).max(90);
            }
            px
        });
        let d = apart(measure(&left, &right));
        assert_eq!(d.at, (37, 61));
        assert!(d.largest > 60.0, "{}", d.largest);
        assert_eq!(d.apart, 1.0 / 8000.0);
        let said = Measured::Apart(d).say();
        assert!(said.starts_with("The right pane is 2.0 % brighter. Beyond that: mean 0."), "{said}");
        assert!(said.contains("0.013 % of the pixels more than 2 apart"), "{said}");
        assert!(said.ends_with("at 37, 61."), "{said}");
    }

    /// Where the left pane is clipped the light was that much or more, so a
    /// right pane that kept more of it is not apart. A right pane darker
    /// than the clipped left allows is.
    #[test]
    fn a_clipped_highlight_is_not_a_difference_and_a_dark_spot_in_it_is() {
        let left = picture(40, 40, |x, y| if x < 20 { [255; 3] } else { scene(x, y, 0.5).map(byte) });
        let brighter = |x: usize, y: usize| {
            if x < 20 {
                [255; 3]
            } else {
                scene(x, y, 0.5).map(|v| byte(v * 0.9))
            }
        };
        let d = apart(measure(&left, &picture(40, 40, brighter)));
        assert!((d.gain - 0.9).abs() < 0.01, "{}", d.gain);
        assert!(d.largest <= APART, "{}", d.largest);
        let spot = |x: usize, y: usize| if (x, y) == (5, 6) { [255, 40, 255] } else { brighter(x, y) };
        let d = apart(measure(&left, &picture(40, 40, spot)));
        assert_eq!(d.at, (5, 6));
        assert!(d.largest > 150.0, "{}", d.largest);
    }

    #[test]
    fn panes_of_two_frames_are_not_measured() {
        let left = picture(6, 4, |_, _| [10; 3]);
        let right = picture(8, 4, |_, _| [10; 3]);
        let measured = measure(&left, &right);
        assert_eq!(measured, Measured::Frames { left: (6, 4), right: (8, 4) });
        assert_eq!(
            measured.say(),
            "The panes are not one frame, 6×4 beside 8×4. Their difference is not measured."
        );
        let none = Picture { width: 0, height: 0, rgba: Vec::new() };
        assert!(matches!(measure(&none, &none), Measured::Frames { .. }));
    }

    /// Two black pictures have no channel to read a brightness from.
    #[test]
    fn panes_without_light_are_equally_bright() {
        let black = picture(8, 8, |_, _| [0; 3]);
        let d = apart(measure(&black, &black));
        assert_eq!(d.gain, 1.0);
        assert!(d.largest < 1e-9, "{d:?}");
    }

    #[test]
    fn a_small_share_keeps_its_digits() {
        assert_eq!(share(0.25), "25.0 %");
        assert_eq!(share(0.001), "0.1 %");
        assert_eq!(share(0.00013), "0.013 %");
        assert_eq!(share(0.000005), "0.001 %");
        assert_eq!(share(0.000001), "under 0.001 %");
    }
}
