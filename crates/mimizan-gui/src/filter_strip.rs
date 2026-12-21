//! The filter strip: the taking filters as one row over the paper strip,
//! as on the phone. The width is shared in equal fields, one type size
//! whatever stands in them; a row too narrow for equal fields gives every
//! field the room its own word needs. The chosen field is written in the glass's
//! own colour with a line under it that slides when the choice moves, the
//! others are grey. A click chooses, a finger drawn along the row scrubs.
//! A field the file cannot answer (a calibrated mix with no camera file,
//! the camera's matrix with none in the file) is dimmed and says why.

use egui::{pos2, vec2, Align2, Color32, CursorIcon, FontId, Rect, Sense, Stroke, Ui};
use mimizan_core::mix::ColorFilter;

/// Height of the strip, points.
const STRIP_H: f32 = 24.0;
/// Room each label keeps to its neighbours.
const FIELD_PAD: f32 = 10.0;
/// The underline's share of its field.
const LINE_SHARE: f32 = 0.6;

/// One field of the strip.
pub struct Field {
    pub label: String,
    /// The glass held up to the light; white for no glass.
    pub ink: Color32,
    /// Shown, not offered.
    pub dimmed: bool,
    pub hover: String,
}

impl Field {
    pub fn new(label: impl Into<String>, ink: Color32, hover: impl Into<String>) -> Self {
        Self { label: label.into(), ink, dimmed: false, hover: hover.into() }
    }

    pub fn dimmed(mut self, dimmed: bool) -> Self {
        self.dimmed = dimmed;
        self
    }
}

fn font() -> FontId {
    FontId::proportional(13.0)
}

/// The width below which `labels` in equal fields would touch.
pub fn min_width(ui: &Ui, labels: &[&str]) -> f32 {
    let widest = labels.iter().map(|l| label_width(ui, l)).fold(0.0f32, f32::max);
    (widest + FIELD_PAD) * labels.len().max(1) as f32
}

/// The width below which `labels` would touch with every field as wide
/// as its own word: the least the strip can be drawn at.
pub fn fitted_min_width(ui: &Ui, labels: &[&str]) -> f32 {
    labels.iter().map(|l| label_width(ui, l) + FIELD_PAD).sum()
}

fn label_width(ui: &Ui, label: &str) -> f32 {
    ui.painter().layout_no_wrap(label.to_owned(), font(), Color32::WHITE).size().x
}

/// Where the fields stand: `labels.len() + 1` edges from `left` to
/// `left + width`. Equal fields while the widest word has its room in
/// one; else every field its own word, the room left over shared out
/// evenly.
fn field_edges(left: f32, width: f32, labels: &[f32]) -> Vec<f32> {
    let n = labels.len().max(1);
    let widest = labels.iter().copied().fold(0.0f32, f32::max);
    let equal = (widest + FIELD_PAD) * n as f32 <= width;
    let spare = (width - labels.iter().sum::<f32>()) / n as f32;
    let mut edges = Vec::with_capacity(n + 1);
    let mut x = left;
    edges.push(x);
    for k in 0..n {
        x += if equal { width / n as f32 } else { labels.get(k).copied().unwrap_or(0.0) + spare };
        edges.push(x);
    }
    edges[n] = left + width;
    edges
}

/// The glass by its short name, as the phone writes it.
pub fn filter_short(f: ColorFilter) -> &'static str {
    match f {
        ColorFilter::None => "Pan",
        ColorFilter::Yellow8 => "Y8",
        ColorFilter::YellowGreen11 => "YG11",
        ColorFilter::Orange16 => "O16",
        ColorFilter::Red25 => "R25",
        ColorFilter::Green58 => "G58",
        ColorFilter::Blue47 => "B47",
    }
}

/// The glass's own colour, as it looks held up to the light; the same on
/// the phone.
pub fn filter_ink(f: ColorFilter) -> Color32 {
    match f {
        ColorFilter::None => Color32::WHITE,
        ColorFilter::Yellow8 => Color32::from_rgb(255, 217, 51),
        ColorFilter::YellowGreen11 => Color32::from_rgb(191, 230, 64),
        ColorFilter::Orange16 => Color32::from_rgb(255, 153, 51),
        ColorFilter::Red25 => Color32::from_rgb(255, 82, 66),
        ColorFilter::Green58 => Color32::from_rgb(77, 217, 102),
        ColorFilter::Blue47 => Color32::from_rgb(102, 148, 255),
    }
}

/// Draws the strip; `selected` is the field written in colour, none for a
/// mix that is no preset. Returns the field a click or a scrub chose.
pub fn filter_strip(
    ui: &mut Ui,
    id_salt: &str,
    fields: &[Field],
    selected: Option<usize>,
    width: f32,
) -> Option<usize> {
    let n = fields.len().max(1);
    let (rect, response) = ui.allocate_exact_size(vec2(width, STRIP_H), Sense::click_and_drag());
    let id = ui.make_persistent_id(id_salt);
    let words: Vec<f32> = fields.iter().map(|f| label_width(ui, &f.label)).collect();
    let edges = field_edges(rect.left(), rect.width(), &words);
    let field_at = |x: f32| -> usize { edges[1..n].iter().take_while(|e| x >= **e).count() };

    // A click, or a scrub: the field under the pointer, if it answers.
    let mut chosen: Option<usize> = None;
    if response.clicked() || response.dragged() {
        if let Some(p) = response.interact_pointer_pos() {
            let k = field_at(p.x);
            if Some(k) != selected && fields.get(k).is_some_and(|f| !f.dimmed) {
                chosen = Some(k);
            }
        }
    }
    let shown = chosen.or(selected);

    let hovered = response.hover_pos().filter(|p| rect.contains(*p)).map(|p| field_at(p.x));
    if let Some(k) = hovered {
        if fields.get(k).is_some_and(|f| !f.dimmed) {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
    }

    if ui.is_rect_visible(rect) {
        let painter = ui.painter_at(rect);
        let weak = ui.visuals().weak_text_color();
        for (k, f) in fields.iter().enumerate() {
            let field =
                Rect::from_min_size(pos2(edges[k], rect.top()), vec2(edges[k + 1] - edges[k], STRIP_H));
            let colour = if Some(k) == shown {
                f.ink
            } else if f.dimmed {
                weak.linear_multiply(0.45)
            } else if hovered == Some(k) {
                ui.visuals().text_color()
            } else {
                weak
            };
            painter.text(
                pos2(field.center().x, field.center().y - 2.0),
                Align2::CENTER_CENTER,
                &f.label,
                font(),
                colour,
            );
        }
        // The line under the chosen field, sliding to it.
        if let Some(k) = shown.filter(|k| *k < n) {
            let target = (edges[k] + edges[k + 1]) / 2.0;
            let x = ui.ctx().animate_value_with_time(id.with("line"), target, 0.15);
            let half = (edges[k + 1] - edges[k]) * LINE_SHARE / 2.0;
            let y = rect.bottom() - 1.5;
            let ink = fields.get(k).map(|f| f.ink).unwrap_or(Color32::WHITE);
            painter.line_segment([pos2(x - half, y), pos2(x + half, y)], Stroke::new(2.0, ink));
        }
    }

    if let Some(k) = hovered {
        if let Some(f) = fields.get(k) {
            response.on_hover_text(&f.hover);
        }
    }
    chosen
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_row_with_room_is_shared_in_equal_fields() {
        let edges = field_edges(20.0, 400.0, &[30.0, 60.0, 40.0, 50.0]);
        assert_eq!(edges, vec![20.0, 120.0, 220.0, 320.0, 420.0]);
    }

    /// Too narrow for four fields of the widest word: every word keeps the
    /// same room beside it, and the row is still filled to its end.
    #[test]
    fn a_narrow_row_gives_every_field_its_own_word() {
        let words = [30.0, 90.0, 40.0, 50.0];
        let edges = field_edges(20.0, 260.0, &words);
        assert_eq!(edges.len(), 5);
        assert_eq!((edges[0], edges[4]), (20.0, 280.0));
        for (k, w) in words.iter().enumerate() {
            let beside = edges[k + 1] - edges[k] - w;
            assert!((beside - 12.5).abs() < 1e-3, "field {k}: {beside}");
        }
    }

    #[test]
    fn the_two_layouts_meet_where_the_widest_word_just_fits() {
        let words = [30.0, 60.0];
        let at = (60.0 + FIELD_PAD) * 2.0;
        assert_eq!(field_edges(0.0, at, &words), vec![0.0, 70.0, 140.0]);
        let below = field_edges(0.0, at - 1.0, &words);
        assert!(below[1] < 70.0 && below[1] > 30.0, "{below:?}");
    }
}
