//! The quick guide: the way from the file to the print in four steps, in
//! type larger than the windows', and a handful of things worth knowing.
//!
//! It stands in the Negative window while no picture is open, and again
//! whenever *Help* or F1 asks for it: beside the picture, so each step can
//! be done while it is read. What a control does in full is its hover
//! text; the guide only says where to go next. A word between asterisks
//! is the name a control carries on screen.

use egui::text::LayoutJob;
use egui::{Color32, FontId, RichText, TextFormat, Ui};

/// A step: what is done, and how.
pub struct Step {
    pub title: &'static str,
    pub body: &'static str,
}

/// The steps, in the order the toolbar numbers its windows.
pub const STEPS: [Step; 4] = [
    Step {
        title: "Open a picture",
        body: "Open *Contact sheet* (G) and double-click a RAW file. Or drop a file or a whole \
               folder, on the window.",
    },
    Step {
        title: "Expose the print",
        body: "In *Enlarger*, drag the grey strip sideways: the print gets lighter or darker. Scroll \
               over the strip for more or less contrast. *Monochrome* prints black and white, \
               *Plate* prints colour.",
    },
    Step {
        title: "Crop and retouch",
        body: "In *Crop*, choose *Free* to drag each edge. *90°* turns the picture. In *Dodge & burn*, \
               set EV, then *Paint*. With *Spotting*, click a speck or draw along a hair. \
               Shift and the wheel size the ring.",
    },
    Step {
        title: "Export",
        body: "In *Print*, choose the file type, the size and the border. Then press *Export*.",
    },
];

/// What is worth knowing beside the steps. `{cmd}` is the command key.
pub const NOTES: [&str; 6] = [
    "Scroll over the picture to zoom. A double click shows it at full size.",
    "{cmd}+Z takes one step back, *Reset all* every step. C copies the look, V pastes it.",
    "When you leave a picture, the program asks whether to keep its settings. They go into a small \
     file beside the RAW. The RAW itself is never changed.",
    "An X-Trans RAF takes a while the first time. Mimizan shows its DNG and keeps the original RAF beside it.",
    "G opens the *Contact sheet*. Click a folder to enter it. Filter, then {cmd}+A selects the matches. P marks picks, 1–5 rates them. Shift+V chooses what to paste. G takes you back.",
    "Rest the pointer on a control to see what it does. *Help* or F1 brings this guide back.",
];

/// Type sizes, points: the windows' own text is 12.5.
const TITLE: f32 = 16.0;
const BODY: f32 = 14.0;
/// The number of a step, in the amber of the darkroom.
const NUMBER: Color32 = crate::paper_strip::AMBER;
/// The column the numbers and the dashes stand in.
const MARK_W: f32 = 22.0;

/// `text` laid out at `size`, the words between asterisks in `strong`
/// and the rest in `ink`.
fn marked(text: &str, size: f32, ink: Color32, strong: Color32) -> LayoutJob {
    let mut job = LayoutJob::default();
    for (i, part) in text.split('*').enumerate() {
        if part.is_empty() {
            continue;
        }
        let color = if i % 2 == 1 { strong } else { ink };
        job.append(
            part,
            0.0,
            TextFormat { font_id: FontId::proportional(size), color, ..Default::default() },
        );
    }
    job
}

/// A row with `mark` in a narrow column at its left and `body` beside it,
/// the lines of `body` wrapped under each other and not under the mark.
fn row(ui: &mut Ui, mark: &str, size: f32, color: Color32, body: impl FnOnce(&mut Ui)) {
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        let line = ui.fonts_mut(|f| f.row_height(&FontId::proportional(size)));
        let (rect, _) = ui.allocate_exact_size(egui::vec2(MARK_W, line), egui::Sense::hover());
        ui.painter().text(rect.left_top(), egui::Align2::LEFT_TOP, mark, FontId::proportional(size), color);
        ui.vertical(body);
    });
}

/// The guide. `command` is the name of the command key on this system.
pub fn show(ui: &mut Ui, command: &str) {
    let ink = ui.visuals().text_color();
    let strong = ui.visuals().strong_text_color();
    for (i, step) in STEPS.iter().enumerate() {
        row(ui, &format!("{}", i + 1), TITLE, NUMBER, |ui| {
            ui.label(RichText::new(step.title).size(TITLE).strong());
            ui.add_space(2.0);
            ui.label(marked(step.body, BODY, ink, strong));
        });
        ui.add_space(12.0);
    }
    ui.separator();
    ui.add_space(6.0);
    ui.label(RichText::new("Good to know").size(BODY).strong());
    ui.add_space(4.0);
    for note in NOTES {
        let note = note.replace("{cmd}", command);
        row(ui, "–", BODY, ui.visuals().weak_text_color(), |ui| {
            ui.label(marked(&note, BODY, ink, strong));
        });
        ui.add_space(5.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The guide is read in a minute: four steps of a few lines, and no
    /// more beside them than a hand counts. The text it replaced was one
    /// paragraph of 1300 characters about sensors and demosaics.
    #[test]
    fn the_guide_stays_short() {
        assert_eq!(STEPS.len(), 4);
        for step in &STEPS {
            assert!(step.title.len() <= 24, "{}", step.title);
            assert!(step.body.len() <= 220, "{}: {}", step.title, step.body.len());
        }
        assert!(NOTES.len() <= 6);
        assert!(NOTES.iter().all(|n| n.len() <= 180));
    }

    /// Every asterisk has its partner, or a whole sentence would be set
    /// as the name of a control; and what stands between two of them is
    /// laid out without them.
    #[test]
    fn the_names_of_controls_are_marked_in_pairs() {
        let texts = STEPS.iter().map(|s| s.body).chain(NOTES);
        for text in texts {
            assert_eq!(text.matches('*').count() % 2, 0, "{text}");
        }
        let job = marked("In *Print*, press *Export*.", BODY, Color32::GRAY, Color32::WHITE);
        assert_eq!(job.text, "In Print, press Export.");
        let strong: Vec<&str> = job
            .sections
            .iter()
            .filter(|s| s.format.color == Color32::WHITE)
            .map(|s| &job.text[s.byte_range.start.0..s.byte_range.end.0])
            .collect();
        assert_eq!(strong, ["Print", "Export"]);
    }

    /// The steps name the controls as the toolbar and the windows do.
    #[test]
    fn the_steps_name_the_controls_on_screen() {
        let names = |i: usize| -> Vec<&str> { STEPS[i].body.split('*').skip(1).step_by(2).collect() };
        assert_eq!(names(0), ["Contact sheet"]);
        assert_eq!(names(1), ["Enlarger", "Monochrome", "Plate"]);
        assert_eq!(names(2), ["Crop", "Free", "90°", "Dodge & burn", "Paint", "Spotting"]);
        assert_eq!(names(3), ["Print", "Export"]);
    }
}
