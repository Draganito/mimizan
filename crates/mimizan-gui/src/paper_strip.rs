//! The paper strip: the one control the paper has, as on the phone.
//!
//! The axis is the scene, one zone per stop, from five stops under the
//! grey card up to the clip, two and a half stops above it, where green
//! is full (a burnt highlight may stand above it in the negative; the
//! strip is the wedge up to the clip); the card stands at the mark, two
//! thirds along. Each
//! slice is the paper's value for that grey under the current pair of
//! exposures. So the strip is the print of a grey wedge, every slice of
//! it a grey of its own, and the two exposures only move the greys along
//! it. The phone's strip has the same axis. A
//! drag moves both exposures together, the whole print lighter or darker,
//! as one more or less second under the enlarger. The wheel over the strip
//! is the grade: hard light against soft, one twelfth of a stop per
//! notch, from grade 00 to grade 5 and no further, with the print's
//! mid-grey left where it is (`SplitGrade::graded`): the ramp turns
//! round that tone, steeper or flatter, and does not slide. A double click is the base print, and
//! a second one brings the pair back: the pair of this picture, another
//! picture has its own. The strip says nothing in words: the pair it
//! stands for is in the recipe file. Until the grade or the exposure
//! has been moved three times, the strip carries one sentence, in the
//! amber of its frame.
//!
//! Nothing here touches the paper's arithmetic: the pair the strip hands
//! back is the core's. The grade is on twelfths, and so is the way of a
//! drag; the two times stand where the speed match of the grade puts
//! them, between the twelfths. The drag
//! moves the exposure, within ±[`STOP_LIMIT`] of the speed-matched time of
//! the grade; one filter's time may stand further out, so grade 5 still
//! has its three stops of light.

use crate::session::Screen;
use egui::{pos2, vec2, Color32, CursorIcon, Event, Id, MouseWheelUnit, Rect, Sense, Shape, Stroke, Ui};
use mimizan_core::paper::{SplitGrade, STOP_LIMIT};
use mimizan_core::zone;

/// Height of the strip, points.
const STRIP_H: f32 = 36.0;
/// Stops of the scene the strip shows under the grey card.
const BELOW: f64 = 5.0;
/// Slices the ramp is drawn in.
const SAMPLES: usize = 192;
/// Stops of exposure a drag across the whole strip moves, as on the phone.
const DRAG_STOPS: f64 = STOP_LIMIT;
/// Points of trackpad scroll that count as one notch of a wheel.
const WHEEL_POINTS: f32 = 50.0;
/// The darkroom's amber: the strip's frame off the base print.
pub const AMBER: Color32 = Color32::from_rgb(255, 170, 60);

/// Print value shown as the print grey: the grey the picture beside the
/// strip shows that value as (`Screen`).
fn grey(v: f64, screen: Screen) -> Color32 {
    Color32::from_gray(screen.byte(v))
}

/// Stops of the scene over the grey card: up to the clip, linear 1.
fn above() -> f64 {
    -zone::GRAY_CARD.log2()
}

/// Where a grey `stops` from the grey card stands, as a part of the
/// strip's width. The card itself is at `frac_of(0.0)`.
fn frac_of(stops: f64) -> f64 {
    (stops + BELOW) / (BELOW + above())
}

/// Linear grey at `frac` of the strip's width: [`BELOW`] stops under the
/// grey card at the left edge, the clip at the right.
fn linear_at(frac: f64) -> f64 {
    (zone::GRAY_CARD * (frac * (BELOW + above()) - BELOW).exp2()).clamp(0.0, 1.0)
}

/// The whole stops from the grey card that lie inside the strip, the
/// edges left out: the ticks.
fn zone_ticks() -> impl Iterator<Item = f64> {
    let first = 1 - BELOW.ceil() as i32;
    (first..).map(f64::from).take_while(|&stops| stops < above())
}

/// The sentence in the strip, until [`GRADE_HINT_MOVES`] real moves.
pub const GRADE_HINT: &str = "Scroll to change the grade, drag to change the exposure time.";

/// Moves that change the grade or the exposure, after which the sentence goes.
pub const GRADE_HINT_MOVES: u8 = 3;

/// The sentence is up while fewer than [`GRADE_HINT_MOVES`] moves are remembered.
pub fn grade_hint_shows(moves: u8) -> bool {
    moves < GRADE_HINT_MOVES
}

/// Remember `gestures` more moves, and stop at [`GRADE_HINT_MOVES`].
pub fn grade_hint_advance(moves: u8, gestures: u8) -> u8 {
    moves.saturating_add(gestures).min(GRADE_HINT_MOVES)
}

/// Draws the strip for `split` and lets the pointer move it. `picture`
/// names the picture the pair belongs to: what a double click remembers
/// is kept under it, so it is not handed to the next picture.
///
/// The count is the moves of this frame that changed the pair: one for a
/// drag that ends somewhere else, one for a double click that changes it,
/// and one for each notch of the wheel that turns the grade. `hint` writes
/// [`GRADE_HINT`] in the strip, in its amber, a little larger than the
/// line under it.
pub fn paper_strip(
    ui: &mut Ui,
    picture: Id,
    split: &mut SplitGrade,
    width: f32,
    screen: Screen,
    hint: bool,
) -> u8 {
    let mut gestures = 0u8;
    let (rect, response) = ui.allocate_exact_size(vec2(width, STRIP_H), Sense::click_and_drag());
    let painter = ui.painter_at(rect);
    let id = response.id;
    let remembered = id.with("remembered").with(picture);
    let off = split.soft.abs() >= 1.0 / 24.0 || split.hard.abs() >= 1.0 / 24.0;

    // A double click: the base print, or the pair the last one left.
    type Pair = (f64, f64);
    let before_click = (split.soft, split.hard);
    if response.double_clicked() {
        if off {
            ui.data_mut(|d| d.insert_temp::<Pair>(remembered, (split.soft, split.hard)));
            split.soft = 0.0;
            split.hard = 0.0;
        } else if let Some((s, h)) = ui.data(|d| d.get_temp::<Pair>(remembered)) {
            split.soft = s;
            split.hard = h;
        }
    }
    if (split.soft, split.hard) != before_click {
        gestures = gestures.saturating_add(1);
    }

    // The drag: both exposures by the pointer's way, from the pair as the
    // drag began, so the snap to twelfths never walks.
    if response.drag_started() {
        ui.data_mut(|d| d.insert_temp::<Pair>(id.with("origin"), (split.soft, split.hard)));
    }
    let origin: Option<Pair> = ui.data(|d| d.get_temp::<Pair>(id.with("origin")));
    if response.dragged() {
        if let (Some((s0, h0)), Some(press), Some(pos)) =
            (origin, ui.input(|i| i.pointer.press_origin()), response.interact_pointer_pos())
        {
            let delta = -f64::from(pos.x - press.x) / f64::from(rect.width().max(1.0)) * DRAG_STOPS;
            let (s, h) = shift_grade(s0, h0, delta);
            split.soft = s;
            split.hard = h;
        }
    }
    if response.drag_stopped() {
        if let Some((s0, h0)) = origin {
            if (split.soft, split.hard) != (s0, h0) {
                gestures = gestures.saturating_add(1);
            }
        }
        ui.data_mut(|d| d.remove_temp::<Pair>(id.with("origin")));
    }

    // The wheel: the grade, a twelfth per notch, up is harder; a trackpad
    // adds up to the notch. The raw events, so no scroll area has a say.
    if response.hovered() {
        let lines: f32 = ui.input(|i| {
            i.raw
                .events
                .iter()
                .map(|e| match e {
                    Event::MouseWheel { unit, delta, .. } => {
                        let d = if delta.y != 0.0 { delta.y } else { delta.x };
                        match unit {
                            MouseWheelUnit::Line | MouseWheelUnit::Page => d,
                            MouseWheelUnit::Point => d / WHEEL_POINTS,
                        }
                    }
                    _ => 0.0,
                })
                .sum()
        });
        if lines != 0.0 {
            let acc = ui.data(|d| d.get_temp::<f32>(id.with("wheel"))).unwrap_or(0.0) + lines;
            let notches = acc.trunc();
            ui.data_mut(|d| d.insert_temp::<f32>(id.with("wheel"), acc - notches));
            if notches != 0.0 {
                let before = (split.soft, split.hard);
                *split = split.graded(notches as i32);
                if (split.soft, split.hard) != before {
                    let n = notches.abs().round() as u32;
                    gestures = gestures.saturating_add(u8::try_from(n).unwrap_or(u8::MAX));
                }
            }
        }
    }

    if origin.is_some() {
        ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
    } else if response.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::Grab);
    }

    if ui.is_rect_visible(rect) {
        let curve = split.curve();
        // The ramp: each slice the paper's value for the linear grey of
        // its stop.
        let w = rect.width() / SAMPLES as f32;
        for i in 0..SAMPLES {
            let l = linear_at((i as f64 + 0.5) / SAMPLES as f64);
            let slice =
                Rect::from_min_size(pos2(rect.left() + i as f32 * w, rect.top()), vec2(w + 0.5, STRIP_H));
            painter.rect_filled(slice, 0.0, grey(curve.eval(l), screen));
        }
        // The zones, whole stops from the grey card, as ticks from the top edge.
        let tick = Color32::from_rgba_unmultiplied(128, 128, 128, 150);
        for stops in zone_ticks() {
            let x = rect.left() + rect.width() * frac_of(stops) as f32;
            painter.line_segment(
                [pos2(x, rect.top()), pos2(x, rect.top() + STRIP_H * 0.3)],
                Stroke::new(1.0, tick),
            );
        }
        // The mark: the grey card's place, never moving.
        let mx = rect.left() + rect.width() * frac_of(0.0) as f32;
        let ink = if off { AMBER } else { Color32::WHITE };
        painter.add(Shape::convex_polygon(
            vec![pos2(mx - 5.0, rect.bottom()), pos2(mx + 5.0, rect.bottom()), pos2(mx, rect.bottom() - 7.0)],
            ink,
            Stroke::NONE,
        ));
        let frame =
            if off { Stroke::new(2.0, AMBER) } else { Stroke::new(1.0, Color32::from_white_alpha(90)) };
        painter.rect_stroke(rect, 4.0, frame, egui::StrokeKind::Inside);
        if hint {
            // Amber on the white end of the wedge: a one-point dark edge
            // keeps the letters, and the letters stay the frame's colour.
            let font = egui::FontId::proportional(14.0);
            let at = rect.center();
            let align = egui::Align2::CENTER_CENTER;
            let edge = Color32::from_black_alpha(220);
            for d in [vec2(-1.0, 0.0), vec2(1.0, 0.0), vec2(0.0, -1.0), vec2(0.0, 1.0)] {
                painter.text(at + d, align, GRADE_HINT, font.clone(), edge);
            }
            painter.text(at, align, GRADE_HINT, font, AMBER);
        }
    }
    gestures
}

// The drag and the wheel are the core's: `SplitGrade::shifted` and
// `SplitGrade::graded`. The phone (`GradeMath` on Android, `Prefs` on
// iOS) takes the same two steps.

/// Add `delta` stops to both exposures, snapped to a twelfth. The exposure
/// stops at ±[`STOP_LIMIT`] of this grade's speed-matched time; the gap
/// stays. The same step as [`SplitGrade::shifted`](mimizan_core::paper::SplitGrade::shifted).
pub fn shift_grade(soft: f64, hard: f64, delta: f64) -> (f64, f64) {
    let pair = SplitGrade::new(soft, hard).shifted(delta);
    (pair.soft, pair.hard)
}

#[cfg(test)]
mod tests {
    use super::*;

    const EPS: f64 = 1e-9;

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < EPS
    }

    #[test]
    fn shift_grade_moves_both_and_keeps_the_gap() {
        let (s, h) = shift_grade(0.5, -0.25, 1.0);
        assert!(close(s, 1.5) && close(h, 0.75));
    }

    #[test]
    fn shift_grade_stops_at_the_exposure_and_keeps_the_gap() {
        // Already open by two stops. Three stops less time is still there,
        // so the soft filter passes −3 and the gap does not close.
        let (s, h) = shift_grade(-1.0, 1.0, -5.0);
        assert!(close(h - s, 2.0));
        assert!(s < -STOP_LIMIT, "{s}");
        let (s2, h2) = shift_grade(s, h, -1.0);
        assert!(close(s2, s) && close(h2, h));
        // The other way, from a pair whose harder filter is already long.
        let (s, h) = shift_grade(1.0, 2.0, 5.0);
        assert!(close(h - s, 1.0));
        assert!(h > STOP_LIMIT, "{h}");
        let (s2, h2) = shift_grade(s, h, 1.0);
        assert!(close(s2, s) && close(h2, h));
    }

    #[test]
    fn shift_grade_snaps_the_delta_not_the_pair() {
        let (s, h) = shift_grade(0.0, 0.0, 0.3);
        assert!(close(s, 4.0 / 12.0) && close(h, 4.0 / 12.0));
        assert!(close(shift_grade(0.0, 0.0, f64::NAN).0, 0.0));
        // A pair off the grid keeps its offset: the delta is what snaps.
        let (s, h) = shift_grade(0.1, 0.1, 1.0);
        assert!(close(s, 1.1) && close(h, 1.1));
    }

    /// The strip in a window without a screen, with the wheel turned over it.
    /// The count is every notch of this turn that moved the grade.
    fn wheel_on_strip(ctx: &egui::Context, time: &mut f64, lines: f32, split: &mut SplitGrade) -> u8 {
        let at = pos2(160.0, 26.0);
        let wheel = Event::MouseWheel {
            unit: MouseWheelUnit::Line,
            delta: vec2(0.0, lines),
            phase: egui::TouchPhase::Move,
            modifiers: egui::Modifiers::NONE,
        };
        let mut moved = 0u8;
        // The pointer comes to rest on the strip, then the wheel turns.
        for events in [vec![Event::PointerMoved(at)], vec![], vec![wheel], vec![]] {
            *time += 0.02;
            let screen_rect = Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(400.0, 300.0)));
            let input = egui::RawInput { events, time: Some(*time), screen_rect, ..Default::default() };
            let mut output = ctx.run_ui(input, |ui| {
                let strip = Rect::from_min_size(pos2(10.0, 8.0), vec2(300.0, STRIP_H));
                ui.scope_builder(egui::UiBuilder::new().max_rect(strip), |ui| {
                    moved = moved.saturating_add(paper_strip(
                        ui,
                        Id::new("a.nef"),
                        split,
                        300.0,
                        Screen::PRINT,
                        false,
                    ));
                });
            });
            // The test has no renderer. The font atlas is left unapplied on purpose.
            output.textures_delta.clear();
        }
        moved
    }

    /// The wheel is the grade and nothing else. Before, it kept the mean
    /// of the two times and ran to their limit: by grade 5 the grey card
    /// had gone from density 0.67 to 1.33, so every change of grade had to
    /// be followed by a drag, and past grade 5 forty-eight more notches
    /// only made the print darker. After that the two times stood on
    /// twelfths, and the card still went up and down by 0.06 of density
    /// from one notch to the next: three notches lighter, then one that
    /// took the print back.
    #[test]
    fn the_wheel_turns_the_grade_and_leaves_the_grey_card_at_its_tone() {
        use mimizan_core::paper::{grade_ends, grade_label, GREY_DENSITY};
        use mimizan_core::zone::GRAY_CARD;
        let ctx = egui::Context::default();
        let mut time = 0.0;
        let mut split = SplitGrade::default();
        let mut worst = 0.0f64;
        let mut names = vec![grade_label(split.curve().grade())];
        // A tone a stop over the card: lighter with every notch harder.
        let over = |s: &SplitGrade| s.curve().eval(GRAY_CARD * 2.0);
        let mut last = over(&split);
        // Up, a notch at a time, well past the hard end.
        for notch in 0..40 {
            wheel_on_strip(&ctx, &mut time, 1.0, &mut split);
            worst = worst.max((split.curve().density(GRAY_CARD) - GREY_DENSITY).abs());
            names.push(grade_label(split.curve().grade()));
            assert!(over(&split) >= last, "notch {notch} took the print back");
            last = over(&split);
        }
        assert!(worst < 1e-4, "the grey card moved by {worst:.5} of density");
        assert_eq!(names.last().map(String::as_str), Some("5"));
        // It is the core's step, and it stopped at the end of the grades.
        let (_, hard_end) = grade_ends();
        assert!((1..40).contains(&hard_end), "hard end {hard_end}");
        assert_eq!(split, SplitGrade::default().graded(40));
        assert_eq!(split, SplitGrade::default().graded(hard_end));
        // Down again by as many notches as it went up: the base print.
        for _ in 0..hard_end {
            wheel_on_strip(&ctx, &mut time, -1.0, &mut split);
        }
        assert_eq!((split.soft, split.hard), (0.0, 0.0));
        // Three lines in one turn are three notches.
        wheel_on_strip(&ctx, &mut time, -3.0, &mut split);
        assert_eq!(split, SplitGrade::default().graded(-3));
    }

    /// The strip in a window without a screen, with a double click on it.
    /// The count is one when the click changed the pair.
    fn double_click_on_strip(
        ctx: &egui::Context,
        time: &mut f64,
        picture: &str,
        split: &mut SplitGrade,
    ) -> u8 {
        use egui::{Modifiers, PointerButton};
        let at = pos2(160.0, 26.0);
        let button = |pressed| Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        let mut moved = 0u8;
        for events in [
            vec![Event::PointerMoved(at)],
            vec![button(true)],
            vec![button(false)],
            vec![button(true)],
            vec![button(false)],
        ] {
            *time += 0.02;
            let screen_rect = Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(400.0, 300.0)));
            let input = egui::RawInput { events, time: Some(*time), screen_rect, ..Default::default() };
            let mut output = ctx.run_ui(input, |ui| {
                let strip = Rect::from_min_size(pos2(10.0, 8.0), vec2(300.0, STRIP_H));
                ui.scope_builder(egui::UiBuilder::new().max_rect(strip), |ui| {
                    moved = moved.saturating_add(paper_strip(
                        ui,
                        Id::new(picture),
                        split,
                        300.0,
                        Screen::PRINT,
                        false,
                    ));
                });
            });
            output.textures_delta.clear();
        }
        moved
    }

    /// The pair a double click brings back is this picture's. Before, the
    /// strip kept one pair for the window, and the first double click on
    /// the next picture gave it the last picture's exposures.
    #[test]
    fn a_double_click_does_not_bring_back_another_pictures_pair() {
        let ctx = egui::Context::default();
        let mut time = 0.0;
        let mut first = SplitGrade::new(-0.75, 0.5);
        assert_eq!(double_click_on_strip(&ctx, &mut time, "a.nef", &mut first), 1);
        assert_eq!((first.soft, first.hard), (0.0, 0.0), "the base print");
        // The next picture, at its base print: nothing of its own to bring back.
        time += 5.0;
        let mut second = SplitGrade::default();
        assert_eq!(double_click_on_strip(&ctx, &mut time, "b.nef", &mut second), 0);
        assert_eq!((second.soft, second.hard), (0.0, 0.0), "the next picture");
        // Back on the first picture its pair is still there.
        time += 5.0;
        assert_eq!(double_click_on_strip(&ctx, &mut time, "a.nef", &mut first), 1);
        assert_eq!((first.soft, first.hard), (-0.75, 0.5), "the first picture's pair");
    }

    /// The sentence stays for a new install and goes after three moves
    /// that changed the grade or the exposure. A notch that finds the
    /// grade already at its end is not one of them, and a drag that
    /// comes back to where it began is not either.
    #[test]
    fn the_hint_goes_after_three_moves_that_change_the_pair() {
        assert_eq!(GRADE_HINT, "Scroll to change the grade, drag to change the exposure time.");
        assert!(grade_hint_shows(0) && grade_hint_shows(2));
        assert!(!grade_hint_shows(3));
        assert_eq!(grade_hint_advance(0, 1), 1);
        assert_eq!(grade_hint_advance(2, 1), 3);
        assert_eq!(grade_hint_advance(2, 5), 3);
        assert_eq!(grade_hint_advance(3, 1), 3);

        let ctx = egui::Context::default();
        let mut time = 0.0;
        let mut split = SplitGrade::default();
        assert_eq!(wheel_on_strip(&ctx, &mut time, 1.0, &mut split), 1);
        assert_eq!(wheel_on_strip(&ctx, &mut time, 3.0, &mut split), 3);
        let end = SplitGrade::default().graded(-100);
        let mut stuck = end.clone();
        assert_eq!(wheel_on_strip(&ctx, &mut time, -5.0, &mut stuck), 0);
        assert_eq!((stuck.soft, stuck.hard), (end.soft, end.hard));

        let mut dragged = SplitGrade::default();
        assert_eq!(drag_on_strip(&ctx, &mut time, 80.0, &mut dragged), 1);
        assert_ne!((dragged.soft, dragged.hard), (0.0, 0.0));
        assert_eq!(drag_on_strip(&ctx, &mut time, 0.0, &mut dragged), 0);
    }

    /// Press, move `dx` pixels, release. A move of 0 comes back to the start.
    fn drag_on_strip(ctx: &egui::Context, time: &mut f64, dx: f32, split: &mut SplitGrade) -> u8 {
        use egui::{Modifiers, PointerButton};
        let start = pos2(160.0, 26.0);
        let end = pos2(160.0 - dx, 26.0);
        let button = |pos, pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        let mut moved = 0u8;
        for events in [
            vec![Event::PointerMoved(start)],
            vec![button(start, true)],
            vec![Event::PointerMoved(end)],
            vec![button(end, false)],
            vec![],
        ] {
            *time += 0.02;
            let screen_rect = Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(400.0, 300.0)));
            let input = egui::RawInput { events, time: Some(*time), screen_rect, ..Default::default() };
            let mut output = ctx.run_ui(input, |ui| {
                let strip = Rect::from_min_size(pos2(10.0, 8.0), vec2(300.0, STRIP_H));
                ui.scope_builder(egui::UiBuilder::new().max_rect(strip), |ui| {
                    moved = moved.saturating_add(paper_strip(
                        ui,
                        Id::new("drag.nef"),
                        split,
                        300.0,
                        Screen::PRINT,
                        false,
                    ));
                });
            });
            output.textures_delta.clear();
        }
        moved
    }

    /// Every slice of the strip is a grey of its own. Before, the strip
    /// ran five stops above the grey card, but the scene ends at the clip,
    /// two and a half above it: the right quarter was one flat tone under
    /// every pair.
    #[test]
    fn every_slice_of_the_strip_is_its_own_grey() {
        let greys: Vec<f64> = (0..SAMPLES).map(|i| linear_at((i as f64 + 0.5) / SAMPLES as f64)).collect();
        let flat = greys.windows(2).filter(|w| w[1] <= w[0]).count();
        assert_eq!(flat, 0, "{flat} of {SAMPLES} slices repeat the one before");
    }

    /// The strip is the paper beside the picture: a slice is the grey the
    /// picture shows that print value as. Under a plate in sRGB that is
    /// the file's sample, the sRGB encoding of the light the value stands
    /// for; under the grey sheet and a plate in the Adobe space the value
    /// itself, as it was.
    #[test]
    fn a_slice_is_the_grey_the_picture_shows() {
        use crate::session::PlateView;
        use mimizan_core::kodak::srgb_encode;
        use mimizan_core::plate::{PlateSpace, PlateWeights};
        use mimizan_core::tone::Tone;
        let plate = |space| PlateView { weights: PlateWeights::channels(), space, lamps: [0.0; 3] };
        let tone = Tone::paper();
        let curve = SplitGrade::default().curve();
        let on_srgb = Screen::of(&tone, Some(&plate(PlateSpace::Srgb)));
        let on_adobe = Screen::of(&tone, Some(&plate(PlateSpace::AdobeRgb)));
        let (mut last, mut lower) = (0u8, 0usize);
        for i in 0..SAMPLES {
            let v = curve.eval(linear_at((i as f64 + 0.5) / SAMPLES as f64));
            let was = Color32::from_gray((v.clamp(0.0, 1.0) * 255.0).round() as u8);
            assert_eq!(grey(v, Screen::PRINT), was, "slice {i}");
            assert_eq!(grey(v, on_adobe), was, "slice {i}");
            let want = (srgb_encode(v.powf(2.2)) * 255.0).round() as u8;
            assert_eq!(grey(v, on_srgb), Color32::from_gray(want), "slice {i}");
            assert!(want >= last, "the strip falls at slice {i}");
            last = want;
            lower += (want < was.r()) as usize;
        }
        assert!(lower > SAMPLES / 8, "{lower} slices stand lower under the sRGB plate");
    }

    #[test]
    fn the_strip_runs_from_five_stops_under_the_card_to_the_clip() {
        assert!(close(linear_at(0.0), zone::GRAY_CARD / 32.0));
        assert!(close(linear_at(frac_of(0.0)), zone::GRAY_CARD));
        assert!(close(linear_at(frac_of(1.0)), zone::GRAY_CARD * 2.0));
        assert!(close(linear_at(frac_of(-3.0)), zone::GRAY_CARD / 8.0));
        assert!(close(linear_at(1.0), 1.0));
        assert!(close(frac_of(above()), 1.0) && close(frac_of(-BELOW), 0.0));
        // The card stands two thirds along, and the ticks are the whole
        // stops between the edges: four under the card, the card, two over.
        assert!((frac_of(0.0) - 0.669).abs() < 1e-3, "{}", frac_of(0.0));
        let ticks: Vec<f64> = zone_ticks().collect();
        assert_eq!(ticks, [-4.0, -3.0, -2.0, -1.0, 0.0, 1.0, 2.0]);
    }
}
