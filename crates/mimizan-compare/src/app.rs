//! The window: the bar, the two panes, the dialogs and the keys.

use crate::algos::{Algo, Kind, Rival, Sensor, ALGOS, RIVALS};
use crate::dialog::{dialog_directory, file_dialog, tool_dialog, tool_directory};
use crate::difference::Measured;
use crate::folder::Again;
use crate::job::{develop_all, panic_text, Asked, Job, Note, Out, Panes};
use crate::picture::{fit_mag, paint, pan_keeping, Tiled, View};
use crate::preview::Preview;
use crate::tools::{load_tools, save_tools, Tools, WhichTool};
use egui_file_dialog::{DialogState, FileDialog};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, TryRecvError};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

/// `slot` 0 is Mimizan. The rivals follow in [`RIVALS`] order.
pub(crate) struct App {
    ctx: egui::Context,
    /// The text of the path field. It is an input: the file is `shown`.
    path: String,
    /// The file the panes show, or are being developed from.
    shown: Option<PathBuf>,
    /// The window title as last sent. Sending one asks for a frame.
    title: String,
    algo: Algo,
    sensor: Option<Sensor>,
    dialog: FileDialog,
    preview: Preview,
    view: View,
    fitted: bool,
    which: usize,
    textures: Vec<Option<Tiled>>,
    errors: Vec<Option<String>>,
    /// How far each rival is from the left pane, once it is measured.
    apart: Vec<Option<Measured>>,
    /// What the job said of the rivals' program.
    remark: Option<String>,
    /// The graphics card the left pane's picture was made on, if it was.
    left_card: Option<String>,
    /// Why the left pane is the processor's picture where *Graphics card*
    /// asked for the card's.
    left_remark: Option<String>,
    status: String,
    job: Option<Job>,
    /// The two programs the rivals are developed with, chosen by hand.
    tools: Tools,
    tool_dialog: FileDialog,
    asking: Option<WhichTool>,
    /// `MIMIZAN_SCREENSHOT`: where the window photographs itself once
    /// the job has ended, and how far it has got with that.
    shot: Option<PathBuf>,
    shot_step: u8,
}

pub(crate) const TITLE: &str = "Mimizan compare";

impl App {
    pub(crate) fn new(file: Option<PathBuf>, ctx: egui::Context) -> Self {
        let n = 1 + RIVALS.len();
        let mut app = Self {
            preview: Preview::new(ctx.clone()),
            ctx,
            path: String::new(),
            shown: None,
            title: TITLE.into(),
            algo: Algo::Separation,
            sensor: None,
            dialog: file_dialog(),
            view: View { mag: 1.0, pan: egui::Vec2::ZERO },
            fitted: false,
            which: 0,
            textures: (0..n).map(|_| None).collect(),
            errors: (0..n).map(|_| None).collect(),
            apart: vec![None; n],
            remark: None,
            left_card: None,
            left_remark: None,
            status: "Open a RAW file, or drop one here.".into(),
            job: None,
            tools: load_tools(),
            tool_dialog: tool_dialog(),
            asking: None,
            shot: std::env::var_os("MIMIZAN_SCREENSHOT").map(PathBuf::from),
            shot_step: 0,
        };
        if let Some(file) = file.filter(|f| !f.as_os_str().is_empty()) {
            app.take_file(file);
        }
        app
    }

    fn working(&self) -> bool {
        self.job.is_some()
    }

    fn rivals(&self) -> &'static [Rival] {
        self.sensor.map(Sensor::rivals).unwrap_or(RIVALS)
    }

    /// The folder the dialog opens in: the file on screen, or home.
    fn open_beside(&self) -> PathBuf {
        dialog_directory(&self.named_file())
    }

    fn open_dialog(&mut self) {
        if self.working() {
            return;
        }
        self.dialog.config_mut().initial_directory = self.open_beside();
        self.dialog.pick_file();
    }

    /// A file from the dialog, a drop or the command line.
    fn take_file(&mut self, path: PathBuf) {
        if self.working() {
            return;
        }
        self.path = path.display().to_string();
        self.develop_file(path, Again::Read);
    }

    /// The file the path field names: the one on screen while the field
    /// still shows its name, and else what was typed there.
    fn named_file(&self) -> PathBuf {
        let typed = self.path.trim();
        match &self.shown {
            Some(shown) if shown.display().to_string() == typed => shown.clone(),
            _ => PathBuf::from(typed),
        }
    }

    fn develop(&mut self, again: Again) {
        self.develop_file(self.named_file(), again);
    }

    fn develop_file(&mut self, raw: PathBuf, again: Again) {
        if self.working() {
            return;
        }
        if !raw.is_file() {
            self.status = not_a_file(&raw);
            return;
        }
        self.fitted = false;
        self.textures.iter_mut().for_each(|t| *t = None);
        self.errors.fill(None);
        self.apart.fill(None);
        self.remark = None;
        self.left_card = None;
        self.left_remark = None;
        self.status = "Developing…".into();
        self.shown = Some(raw.clone());
        self.start(raw, again, Panes::Both);
    }

    /// The other Mimizan path, the rivals staying as they are. `refit`
    /// shows the new picture whole. Without it the view stays where it
    /// is, for a picture of the same frame that is looked at closely.
    fn develop_left(&mut self, refit: bool) {
        if self.working() {
            return;
        }
        let Some(raw) = self.shown.clone() else { return };
        if !raw.is_file() {
            self.status = not_a_file(&raw);
            return;
        }
        if refit {
            self.fitted = false;
        }
        self.textures[0] = None;
        self.errors[0] = None;
        self.apart.fill(None);
        self.left_card = None;
        self.left_remark = None;
        self.status = format!("Developing {}…", self.algo.label());
        self.start(raw, Again::Read, Panes::Left);
    }

    fn start(&mut self, raw: PathBuf, again: Again, panes: Panes) {
        let (tx, rx) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let tools = Arc::new(AtomicUsize::new(0));
        let out = Out { tx, ctx: self.ctx.clone(), stop: Arc::clone(&stop), tools: Arc::clone(&tools) };
        self.job = Some(Job { rx, stop, tools });
        let asked = Asked { algo: self.algo, panes, again, card: self.tools.card };
        let programs = self.tools.clone();
        thread::spawn(move || {
            // A file is never a reason for the window to stay on
            // "Developing…": what stops the job is shown, and it ends.
            let done = catch_unwind(AssertUnwindSafe(|| {
                develop_all(&raw, asked, &programs, &out);
            }));
            if let Err(payload) = done {
                out.missed(0, format!("stopped: {}", panic_text(payload.as_ref())));
            }
            out.send(Note::Finished);
        });
    }

    /// Ends the tools of a running job. A demosaic of this program runs to
    /// its end first.
    fn stop(&mut self) {
        if let Some(job) = &self.job {
            job.stop.store(true, Ordering::Relaxed);
            self.status = "Stopping…".into();
        }
    }

    /// The window closes: the tools are ended and their unfinished files
    /// cleared away before the process is gone and nobody could.
    fn end_job(&mut self) {
        let Some(job) = &self.job else { return };
        job.stop.store(true, Ordering::Relaxed);
        let until = Instant::now() + Duration::from_secs(3);
        while job.tools.load(Ordering::SeqCst) > 0 && Instant::now() < until {
            thread::sleep(Duration::from_millis(20));
        }
    }

    fn poll(&mut self) {
        let Some(job) = self.job.take() else { return };
        let mut finished = false;
        loop {
            let note = match job.rx.try_recv() {
                Ok(note) => note,
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    finished = true;
                    break;
                }
            };
            match note {
                Note::Status(s) => {
                    if !job.stop.load(Ordering::Relaxed) {
                        self.status = s;
                    }
                }
                Note::Sensor(sensor) => {
                    self.sensor = Some(sensor);
                    if !self.algo.fits(sensor) {
                        self.algo = sensor.home();
                    }
                    let n = 1 + sensor.rivals().len();
                    self.textures.resize_with(n, || None);
                    self.errors.resize_with(n, || None);
                    self.apart.resize(n, None);
                    if self.which >= sensor.rivals().len() {
                        self.which = 0;
                    }
                }
                Note::Ready { slot, picture } => {
                    if slot < self.textures.len() {
                        self.textures[slot] = Some(picture);
                        self.errors[slot] = None;
                    }
                }
                Note::Missed { slot, error } => {
                    if slot < self.errors.len() {
                        self.errors[slot] = Some(error);
                    }
                }
                Note::Measured { slot, measured } => {
                    // A number stands only between two pictures on screen.
                    let shown =
                        self.textures[0].is_some() && self.textures.get(slot).is_some_and(Option::is_some);
                    if shown && slot < self.apart.len() {
                        self.apart[slot] = Some(measured);
                    }
                }
                Note::Remark(remark) => self.remark = Some(remark),
                Note::Left { card, remark } => {
                    self.left_card = card;
                    self.left_remark = remark;
                }
                Note::Finished => finished = true,
            }
        }
        if !finished {
            self.job = Some(job);
        } else {
            let erred = self.errors.iter().any(|e| e.is_some());
            self.status = settled_status(job.stop.load(Ordering::Relaxed), erred).to_string();
        }
    }
}

/// What Develop says when the field does not name a file.
fn not_a_file(raw: &Path) -> String {
    if raw.as_os_str().is_empty() {
        "Open a RAW file first.".to_string()
    } else {
        format!("Not a file: {}", raw.display())
    }
}

/// The status line once a job has ended. It says ready only when every
/// pane came through, whatever the last progress text was. A pane's error
/// is shown under the line; the line itself does not say the work goes on.
fn settled_status(stopped: bool, erred: bool) -> &'static str {
    if stopped {
        "Stopped."
    } else if erred {
        "A pane could not be developed."
    } else {
        "Ready. Scroll zooms, drag pans, click the right pane for the next."
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.poll();
        self.dialogs(&ctx);
        self.keys(&ctx);
        self.bar(ui, &ctx);
        self.panes(ui);
        self.photograph(&ctx);
    }

    // eframe's renderer decides the signature: OpenGL here, wgpu on Windows.
    #[cfg(not(target_os = "windows"))]
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.end_job();
    }

    #[cfg(target_os = "windows")]
    fn on_exit(&mut self) {
        self.end_job();
    }
}

impl App {
    /// Takes a dropped file and updates the two file dialogs.
    fn dialogs(&mut self, ctx: &egui::Context) {
        let picking = matches!(self.dialog.state(), DialogState::Open)
            || matches!(self.tool_dialog.state(), DialogState::Open);
        // A drop while a dialog is up would open one file under the
        // dialog and leave the dialog to open another.
        if let Some(file) = ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).next()) {
            if !picking {
                self.take_file(file);
            }
        }
        if self.asking.is_some() {
            self.tool_dialog.update(ctx);
        } else {
            let dialog = &mut self.dialog;
            let preview = &mut self.preview;
            dialog.set_right_panel_width(300.0);
            dialog.update_with_right_panel_ui(ctx, &mut |ui, dia| {
                preview.panel(ui, ctx, dia);
            });
        }
        if let Some(path) = self.tool_dialog.take_picked() {
            if let Some(which) = self.asking.take() {
                self.tools.set(which, path.clone());
                self.status = match save_tools(&self.tools) {
                    Ok(()) => format!("Using {}", path.display()),
                    Err(e) => format!("Using {}. The choice was not kept: {e:#}", path.display()),
                };
            }
        } else if self.asking.is_some() && !matches!(self.tool_dialog.state(), DialogState::Open) {
            self.asking = None;
        }
        if self.asking.is_none() {
            if let Some(path) = self.dialog.take_picked() {
                self.take_file(path);
            }
        }
    }

    /// Reads the keyboard and then sets the window title.
    fn keys(&mut self, ctx: &egui::Context) {
        let picking = matches!(self.dialog.state(), DialogState::Open)
            || matches!(self.tool_dialog.state(), DialogState::Open);
        let mut open = false;
        // A digit or an arrow typed into the path field is text.
        let typing = ctx.egui_wants_keyboard_input();
        ctx.input(|i| {
            if self.working() || picking {
                return;
            }
            if i.modifiers.command && i.key_pressed(egui::Key::O) {
                open = true;
            }
            if typing {
                return;
            }
            let count = self.rivals().len().max(1);
            if i.key_pressed(egui::Key::ArrowRight) {
                self.which = (self.which + 1) % count;
            }
            if i.key_pressed(egui::Key::ArrowLeft) {
                self.which = (self.which + count - 1) % count;
            }
            for (n, key) in
                [egui::Key::Num1, egui::Key::Num2, egui::Key::Num3, egui::Key::Num4, egui::Key::Num5]
                    .into_iter()
                    .enumerate()
            {
                if i.key_pressed(key) && n < self.rivals().len() {
                    self.which = n;
                }
            }
        });
        if open {
            self.open_dialog();
        }
        let title = window_title(self.shown.as_deref());
        if title != self.title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.title = title;
        }
    }

    /// Draws the top bar.
    fn bar(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        egui::Panel::top("bar").show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(!self.working(), egui::Button::new("Open…"))
                    .on_hover_text("Pick a RAW file. Ctrl+O, or ⌘O. A file dropped on the window opens too.")
                    .clicked()
                {
                    self.open_dialog();
                }
                let edit = ui.add(
                    egui::TextEdit::singleline(&mut self.path).desired_width(420.0).hint_text("RAW file"),
                );
                if edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) && !self.working() {
                    self.develop(Again::Read);
                }
                if ui.add_enabled(!self.working(), egui::Button::new("Develop")).clicked() {
                    self.develop(Again::Read);
                }
                if ui.add_enabled(!self.working(), egui::Button::new("Develop again")).clicked() {
                    self.develop(Again::Over);
                }
                if ui
                    .add_enabled(self.working(), egui::Button::new("Stop"))
                    .on_hover_text("End this development. A demosaic of this program runs to its end first.")
                    .clicked()
                {
                    self.stop();
                }
                ui.separator();
                for algo in ALGOS {
                    let on = self.algo == algo;
                    let response = ui
                        .add_enabled(!self.working(), egui::Button::new(algo.label()).selected(on))
                        .on_hover_text(algo.hover());
                    if response.clicked() && self.algo != algo {
                        match self.sensor {
                            Some(sensor) if !algo.fits(sensor) => {
                                self.errors[0] = Some(match sensor {
                                    Sensor::Bayer => {
                                        "This file is Bayer. Separation, AMaZE, RCD, LMMSE, DCB and DHT read it."
                                            .into()
                                    }
                                    Sensor::Xtrans => {
                                        "This file is X-Trans. X-Trans, 3-pass and 1-pass read it.".into()
                                    }
                                });
                            }
                            Some(_) => {
                                self.errors[0] = None;
                                self.algo = algo;
                                self.develop_left(true);
                            }
                            None => self.algo = algo,
                        }
                    }
                    // The box belongs to this path and not to the two
                    // Markesteijns after it.
                    if algo == Algo::Xtrans {
                        self.card_box(ui);
                    }
                }
                ui.separator();
                for (n, rival) in self.rivals().iter().enumerate() {
                    let on = self.which == n;
                    if ui
                        .add_enabled(!self.working(), egui::Button::new(rival.label).selected(on))
                        .on_hover_text(rival.hover())
                        .clicked()
                    {
                        self.which = n;
                    }
                }
                ui.separator();
                self.tool_button(ui, WhichTool::RawTherapee, "RawTherapee…");
                self.tool_button(ui, WhichTool::Dcraw, "dcraw…");
                ui.separator();
                if ui.button("Fit").clicked() {
                    self.fitted = false;
                }
                // One pixel of the picture on one pixel of the screen: a
                // point is two or three of those on a dense display.
                let dense = ctx.pixels_per_point();
                if ui.button("1:1").clicked() {
                    self.view.mag = 1.0 / dense;
                    self.view.pan = egui::Vec2::ZERO;
                    self.fitted = true;
                }
                if let Some(pic) = &self.textures[0] {
                    let pct = self.view.mag * dense * 100.0;
                    ui.label(format!("{pct:.0}%  {}×{}", pic.width, pic.height));
                }
            });
            ui.label(&self.status);
            if let Some(err) = &self.errors[0] {
                ui.colored_label(egui::Color32::from_rgb(190, 70, 60), err);
            }
            if let Some(remark) = &self.left_remark {
                ui.colored_label(egui::Color32::from_rgb(200, 150, 50), remark);
            }
            if let Some(err) = self.errors.get(self.which + 1).and_then(|e| e.as_ref()) {
                ui.colored_label(egui::Color32::from_rgb(190, 70, 60), err);
            }
            let rawtherapee = self.rivals().get(self.which).is_some_and(|r| !matches!(r.kind, Kind::Dht));
            if let Some(remark) = self.remark.as_ref().filter(|_| rawtherapee) {
                ui.colored_label(egui::Color32::from_rgb(200, 150, 50), remark);
            }
            if let Some(measured) = self.apart.get(self.which + 1).and_then(|m| m.as_ref()) {
                ui.label(measured.say()).on_hover_text(
                    "Measured on the two pictures as they are shown, 8 bits a channel. \
                     The brightness between them is taken out first, so the rest is the demosaic. \
                     Where one pane is brighter, rounding to 8 bits alone is a mean near 0.4 \
                     and a pixel up to 2 apart.",
                );
            }
        });
    }

    /// Draws the two pictures.
    fn panes(&mut self, ui: &mut egui::Ui) {
        egui::CentralPanel::default().show(ui, |ui| {
            let rect = ui.available_rect_before_wrap();
            let gap = 6.0;
            let width = ((rect.width() - gap) / 2.0).max(1.0);
            let left = egui::Rect::from_min_size(rect.min, egui::vec2(width, rect.height()));
            let right = egui::Rect::from_min_size(
                egui::pos2(left.right() + gap, rect.min.y),
                egui::vec2(width, rect.height()),
            );
            if !self.fitted {
                if let Some(frame) = self.frame() {
                    self.view.mag = fit_mag(left.size(), frame);
                    self.view.pan = egui::Vec2::ZERO;
                    self.fitted = true;
                }
            }
            let left_id = ui.id().with("left");
            let right_id = ui.id().with("right");
            let left_hit = ui.interact(left, left_id, egui::Sense::click_and_drag());
            let right_hit = ui.interact(right, right_id, egui::Sense::click_and_drag());
            self.gesture(ui, left, &left_hit);
            self.gesture(ui, right, &right_hit);
            let n = self.rivals().len().max(1);
            if right_hit.clicked() && !right_hit.double_clicked() {
                self.which = (self.which + 1) % n;
            }
            let left_title = left_caption(self.algo, self.left_card.as_deref());
            paint(ui, left, &left_title, self.textures[0].as_ref(), &self.view);
            let label = self.rivals().get(self.which).map(|r| r.caption()).unwrap_or_default();
            let right_tex = self.textures.get(self.which + 1).and_then(|t| t.as_ref());
            paint(ui, right, &label, right_tex, &self.view);
        });
    }

    /// `MIMIZAN_SCREENSHOT=window.png`: the window writes a picture of
    /// itself once the job of the file on the command line has ended,
    /// and closes, as the darkroom does for its documents. With
    /// `MIMIZAN_SCREENSHOT_1TO1` a pixel of the panes is a pixel of the
    /// screen, the middle of the frame in the middle of each pane.
    fn photograph(&mut self, ctx: &egui::Context) {
        let Some(path) = self.shot.clone() else { return };
        match self.shot_step {
            0 if !self.working() => {
                if std::env::var_os("MIMIZAN_SCREENSHOT_1TO1").is_some() && self.frame().is_some() {
                    self.view = View { mag: 1.0 / ctx.pixels_per_point(), pan: egui::Vec2::ZERO };
                    self.fitted = true;
                }
                self.shot_step = 1;
                ctx.request_repaint();
            }
            // One frame more, so that what the job sent last is painted.
            1 => {
                self.shot_step = 2;
                ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));
            }
            2 => {
                let shot = ctx.input(|i| {
                    i.events.iter().find_map(|e| match e {
                        egui::Event::Screenshot { image, .. } => Some(Arc::clone(image)),
                        _ => None,
                    })
                });
                if let Some(shot) = shot {
                    let [w, h] = shot.size;
                    let saved = image::RgbaImage::from_raw(w as u32, h as u32, shot.as_raw().to_vec())
                        .ok_or_else(|| "the screenshot is not a picture".to_owned())
                        .and_then(|picture| picture.save(&path).map_err(|e| e.to_string()));
                    if let Err(e) = saved {
                        eprintln!("mimizan-compare: {}: {e}", path.display());
                    }
                    self.shot_step = 3;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
            _ => {}
        }
    }

    /// *Graphics card*: this program's X-Trans demosaic does its first
    /// step on the graphics card. The card's picture is kept beside the
    /// processor's, so the box goes from one to the other, and the view
    /// stays where it is: the two are the same frame.
    fn card_box(&mut self, ui: &mut egui::Ui) {
        let mut on = self.tools.card;
        let fuji = self.sensor != Some(Sensor::Bayer);
        let changed = ui
            .add_enabled(!self.working() && fuji, egui::Checkbox::new(&mut on, "Graphics card"))
            .on_hover_text(
                "This program's X-Trans demosaic does most of its arithmetic on the graphics card: \
                 Metal on a Mac, DirectX 12 on Windows, Vulkan on Linux. It is the same demosaic. The \
                 card works in single precision, so a few values come out a step of sixteen bits \
                 beside the processor's, which the 8 bits of a pane seldom show. The card's picture \
                 is kept beside the processor's, and the box goes from one to the other. Where no \
                 card answers, the card is slower than the processor or gives up on the way, the \
                 pane is the processor's picture and says so.",
            )
            .on_disabled_hover_text(
                "This program's X-Trans demosaic on the graphics card. It is for a Fuji X-Trans file, \
                 and is not changed while a development runs.",
            )
            .changed();
        if !changed {
            return;
        }
        self.tools.card = on;
        let kept = save_tools(&self.tools);
        if self.algo == Algo::Xtrans && self.sensor == Some(Sensor::Xtrans) {
            self.develop_left(false);
        }
        if let Err(e) = kept {
            self.status = format!("The choice was not kept: {e:#}");
        }
    }

    fn tool_button(&mut self, ui: &mut egui::Ui, which: WhichTool, label: &str) {
        let chosen = self.tools.get(which).to_path_buf();
        let tip = if chosen.as_os_str().is_empty() {
            format!("Choose {}. The name on the path is used until then.", which.name())
        } else {
            chosen.display().to_string()
        };
        if ui.add_enabled(!self.working(), egui::Button::new(label)).on_hover_text(tip).clicked() {
            self.open_tool(which);
        }
    }

    fn open_tool(&mut self, which: WhichTool) {
        if self.working() {
            return;
        }
        self.tool_dialog.config_mut().initial_directory = tool_directory(self.tools.get(which));
        self.asking = Some(which);
        self.tool_dialog.pick_file();
    }

    fn frame(&self) -> Option<egui::Vec2> {
        let pic = self.textures[0]
            .as_ref()
            .or_else(|| self.textures.get(self.which + 1).and_then(|p| p.as_ref()))?;
        Some(egui::vec2(pic.width as f32, pic.height as f32))
    }

    fn gesture(&mut self, ui: &egui::Ui, pane: egui::Rect, hit: &egui::Response) {
        let Some(img) = self.frame() else { return };
        if hit.double_clicked() {
            self.view.mag = fit_mag(pane.size(), img);
            self.view.pan = egui::Vec2::ZERO;
            self.fitted = true;
            return;
        }
        if hit.dragged() {
            self.view.pan += hit.drag_delta();
        }
        if hit.hovered() {
            let scroll = ui.input(|i| i.smooth_scroll_delta.y);
            if scroll != 0.0 {
                let old = img * self.view.mag;
                let factor = (scroll * 0.0015).exp();
                let mag = (self.view.mag * factor).clamp(0.02, 32.0);
                let new = img * mag;
                if let Some(pointer) = hit.hover_pos() {
                    self.view.pan = pan_keeping(pane, old, new, self.view.pan, pointer);
                }
                self.view.mag = mag;
                self.fitted = true;
            }
        }
    }
}

/// The title on the left pane: the path, and the graphics card where the
/// picture was made on one.
fn left_caption(algo: Algo, card: Option<&str>) -> String {
    match card {
        Some(card) => format!("{} · {card}", algo.caption()),
        None => algo.caption(),
    }
}

fn window_title(shown: Option<&Path>) -> String {
    match shown.and_then(Path::file_name) {
        Some(name) => format!("{TITLE} — {}", name.to_string_lossy()),
        None => TITLE.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::scratch;

    #[test]
    fn the_status_line_says_ready_only_when_every_pane_came_through() {
        let ready = "Ready. Scroll zooms, drag pans, click the right pane for the next.";
        assert_eq!(settled_status(false, false), ready);
        assert_eq!(settled_status(true, false), "Stopped.");
        assert_eq!(settled_status(true, true), "Stopped.");
        assert_eq!(settled_status(false, true), "A pane could not be developed.");
    }

    #[test]
    fn an_empty_field_and_a_folder_are_named_as_not_a_file() {
        assert_eq!(not_a_file(Path::new("")), "Open a RAW file first.");
        assert_eq!(not_a_file(Path::new("/tmp/no-such-raw")), "Not a file: /tmp/no-such-raw");
        let dir = scratch("notfile");
        assert_eq!(not_a_file(&dir), format!("Not a file: {}", dir.display()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_left_pane_names_the_card_its_picture_was_made_on() {
        assert_eq!(left_caption(Algo::Xtrans, None), "X-Trans · Mimizan");
        assert_eq!(
            left_caption(Algo::Xtrans, Some("Apple M2 (Metal)")),
            "X-Trans · Mimizan · Apple M2 (Metal)"
        );
    }

    #[test]
    fn the_window_is_titled_with_the_file_on_screen() {
        assert_eq!(window_title(None), "Mimizan compare");
        assert_eq!(window_title(Some(Path::new("/photos/DSC.NEF"))), "Mimizan compare — DSC.NEF");
    }
}
