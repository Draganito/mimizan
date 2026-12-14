//! A loupe for one RAW file.
//!
//! The left pane is one Mimizan path. *Separation* is the Bayer frequency
//! separation. *AMaZE*, *RCD*, *LMMSE*, *DCB* and *DHT* are this program's
//! demosaics of a Bayer file. *X-Trans* is this program's demosaic of a Fuji
//! file. *3-pass* and *1-pass* are this program's Markesteijn of that file,
//! false colour off. The right pane is another demosaic of the same
//! mosaic: RawTherapee's RCD, LMMSE, DCB and AMaZE and dcraw's DHT on Bayer,
//! and Markesteijn in four, three, two and one pass on X-Trans.
//! Scroll zooms both panes together, a drag pans both, a click on the
//! right pane steps to the next demosaicer.
//!
//! ```text
//! mimizan-compare photo.NEF
//! ```
//!
//! With no path, Open picks the file. A path on the command line still
//! develops at once, and a file dropped on the window does too.
//!
//! RawTherapee and dcraw are the names on the path, unless *RawTherapee…*
//! or *dcraw…* has pointed at the program. The choice is kept with the
//! darkroom's settings, in `mimizan/compare.tools`.
//!
//! The developed TIFFs land in `photo.mimizan-compare/` beside the RAW and
//! are kept. A second open reads them, as long as the RAW is the file they
//! were developed from. *Develop again* clears the folder and develops
//! what is asked for, so no picture of before stays in it. *Stop* ends a
//! development, and so does closing the window: the tools are ended and
//! what they had not finished is cleared away.
//!
//! The Bayer plate is developed by the `mimizan` command: the one beside
//! this program, the one inside `Mimizan Lab.app` beside it, or the name
//! on the path. `MIMIZAN` names another, `MIMIZAN_CAMERAS` another folder
//! of camera files.
//!
//! *Graphics card* asks the graphics card for the first step of this
//! program's X-Trans demosaic, as the darkroom's box does. The card's
//! picture is kept beside the processor's, as `xtrans-card.tif`, and the
//! box goes from one to the other with the view left where it is. The
//! left pane names the card its picture was made on. Where no card
//! answers, the card is slower than the processor or gives up on the
//! way, the pane is the processor's picture and the window says why.
//!
//! Both panes are the demosaic only, then one camera matrix and the sRGB
//! curve. Nothing else: no paper, no lamps, no sharpening, no noise
//! reduction, no highlight recovery, no automatic brightness. RawTherapee
//! is told to balance the mosaic by the camera's white balance before its
//! demosaic, as this program's demosaics do, and its DCB runs with the
//! enhance pass, as this program's does.
//!
//! The bar above the panes says how far they are apart, in numbers: how much
//! brighter or darker the right one is, which is the two programs' white
//! levels, and beyond that the mean distance of a channel, the share of
//! pixels more than 2 of 255 apart and where the largest is. That is the
//! number to read a port against its original by.
//!
//! The profile and the place of the X-Trans frame were made with
//! RawTherapee 5.11. Another version is named in the window when it is
//! the one that ran.
//!

#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]
#![forbid(unsafe_code)]

mod algos;
mod app;
mod dialog;
mod difference;
mod folder;
mod frame;
mod job;
mod ours;
mod picture;
mod plate;
mod preview;
mod rivals;
#[cfg(test)]
mod testing;
mod tools;

use app::{App, TITLE};
use std::path::PathBuf;

fn main() -> eframe::Result {
    let initial = std::env::args_os().nth(1).map(PathBuf::from);
    let viewport = egui::ViewportBuilder::default()
        .with_inner_size([1440.0, 860.0])
        .with_min_inner_size([800.0, 500.0])
        .with_title(TITLE);
    eframe::run_native(
        TITLE,
        eframe::NativeOptions { viewport, ..Default::default() },
        Box::new(move |cc| Ok(Box::new(App::new(initial, cc.egui_ctx.clone())))),
    )
}
