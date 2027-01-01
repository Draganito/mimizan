//! Exercise whole window transitions without a native window, the user's
//! settings file or timers to make a worker finish in a particular order.
use super::*;
use crate::worker;
use egui::{Event as InputEvent, Key, Modifiers};

fn window() -> App {
    let mut app = App::with_settings(&egui::Context::default(), &Persisted::default(), true);
    app.screenshot_to = None;
    app
}

fn frame(app: &mut App, events: Vec<InputEvent>) -> Vec<egui::epaint::ClippedShape> {
    frame_at_width(app, events, 1360.)
}

fn frame_at_width(app: &mut App, events: Vec<InputEvent>, width: f32) -> Vec<egui::epaint::ClippedShape> {
    let input = egui::RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(width, 860.))),
        events,
        ..Default::default()
    };
    let ctx = app.ctx.clone();
    let mut output = ctx.run_ui(input, |ui| eframe::App::ui(app, ui, &mut eframe::Frame::_new_kittest()));
    output.textures_delta.clear();
    output.shapes
}

fn key(key: Key, pressed: bool) -> InputEvent {
    InputEvent::Key { key, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE }
}

fn press(app: &mut App, k: Key) {
    frame(app, vec![key(k, true), key(k, false)]);
}

fn click(app: &mut App, pos: Pos2) {
    frame(app, vec![InputEvent::PointerMoved(pos)]);
    for pressed in [true, false] {
        frame(
            app,
            vec![InputEvent::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            }],
        );
    }
}

#[test]
fn the_first_toolbar_button_and_both_keys_switch_views_without_a_folder() {
    let mut app = window();
    frame(&mut app, vec![]);
    click(&mut app, Pos2::new(35., 15.));
    assert!(app.contact.open);
    let last = frame(&mut app, vec![key(Key::G, true), key(Key::G, false)]);
    // The centre must still be painted on the last frame of the sheet.
    assert!(last.iter().any(|s| matches!(&s.shape, egui::Shape::Text(t)
        if t.galley.text().contains("Drop a folder of RAW files"))));
    assert!(!app.contact.open);
    frame(&mut app, vec![key(Key::B, true)]);
    assert!(app.contact.open);
    // egui marks the next press of a key still down as a repeat.
    frame(&mut app, vec![key(Key::B, true), key(Key::B, false)]);
    assert!(app.contact.open);
    press(&mut app, Key::B);
    assert!(!app.contact.open);
    press(&mut app, Key::G);
    assert!(app.contact.open);
    click(&mut app, Pos2::new(35., 15.));
    assert!(!app.contact.open);
}

#[test]
fn a_sheet_shortcut_neither_types_through_nor_opens_a_neighbour_behind_the_sheet() {
    let mut app = window();
    let dir = worker::Scratch::new(&std::env::temp_dir()).unwrap();
    std::fs::write(dir.0.join("next.nef"), []).unwrap();
    app.folder = Some(Folder::scan(&dir.0, app.sort, 1).unwrap());
    app.typing = true;
    press(&mut app, Key::B);
    assert!(!app.contact.open);
    frame(&mut app, vec![key(Key::G, true), key(Key::ArrowRight, true)]);
    assert!(app.contact.open && app.current_path.is_none());
    frame(&mut app, vec![key(Key::G, false), key(Key::ArrowRight, false)]);
    click(&mut app, Pos2::new(160., 14.));
    assert!(app.typing);
    press(&mut app, Key::G);
    press(&mut app, Key::B);
    assert!(app.contact.open && app.current_path.is_none());
}

#[test]
fn the_sheet_waits_for_a_listing_and_respects_cancel_on_an_edited_negative() {
    let mut app = with_negative();
    let dir = worker::Scratch::new(&std::env::temp_dir()).unwrap();
    let next = dir.0.join("next.nef");
    std::fs::write(&next, []).unwrap();
    app.folder = Some(Folder::scan(&dir.0, app.sort, 1).unwrap());
    app.current_path = app.developed_path().map(Path::to_owned);
    let original = app.current_path.clone();
    app.recipe_baseline = app.recipe_for_file();
    app.edit.recipe.place += 0.5;
    let edited = app.recipe_for_file();
    press(&mut app, Key::G);
    press(&mut app, Key::ArrowRight);
    assert!(app.contact.open && app.pending_leave.is_none());
    let (tx, rx) = std::sync::mpsc::channel();
    app.folder_asked = Some(dir.0.join("unavailable"));
    app.folder_list = Some(rx);
    press(&mut app, Key::Enter);
    assert!(app.contact.open && app.pending_leave.is_none());
    press(&mut app, Key::G);
    assert!(!app.contact.open);
    press(&mut app, Key::B);
    drop(tx);
    app.take_listing();
    press(&mut app, Key::Enter);
    assert!(!app.contact.open);
    let Some(Leave::Open(target)) = app.pending_leave.clone() else { panic!("expected a save prompt") };
    assert_eq!(target, browser::readable_path(&next));
    press(&mut app, Key::G);
    assert!(!app.contact.open);
    app.answer_save(&app.ctx.clone(), Leave::Open(target), SaveChoice::Cancel);
    assert_eq!(app.current_path, original);
    assert_eq!(app.recipe_for_file(), edited);
    assert!(app.pending_leave.is_none() && app.busy.is_none());
}

#[test]
fn a_dropped_folder_opens_the_sheet_but_a_dropped_raw_opens_in_the_darkroom() {
    #[derive(Debug)]
    struct DropPath(PathBuf);
    impl egui::DroppedFile for DropPath {
        fn path(&self) -> &Path {
            &self.0
        }
        fn bytes(&self) -> Result<Vec<u8>, String> {
            unreachable!("native drops use the path")
        }
    }
    let drop_on = |app: &mut App, path: &Path| {
        let input =
            egui::RawInput { dropped_files: vec![Arc::new(DropPath(path.to_owned()))], ..Default::default() };
        let ctx = app.ctx.clone();
        ctx.run_ui(input, |_| app.handle_events(&ctx)).textures_delta.clear();
    };
    let mut app = window();
    let dir = worker::Scratch::new(&std::env::temp_dir()).unwrap();
    let path = dir.0.join("frame.nef");
    std::fs::write(&path, []).unwrap();
    app.pending_leave = Some(Leave::Quit);
    drop_on(&mut app, &dir.0);
    assert!(!app.contact.open && app.folder_asked.is_none());
    app.pending_leave = None;
    drop_on(&mut app, &dir.0);
    assert!(app.contact.open && app.current_path.is_none());
    assert_eq!(app.folder_asked.as_ref(), Some(&dir.0));
    drop_on(&mut app, &path);
    assert!(!app.contact.open);
    assert_eq!(app.current_path, Some(browser::readable_path(&path)));
}

#[test]
fn the_darkroom_cannot_open_an_old_frame_while_a_folder_is_being_read() {
    let mut app = window();
    let path =
        browser::readable_path(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/bayer/pixel/raw"));
    let folder = browser::Folder::scan(&path, app.sort, 1).unwrap();
    let first = folder.entries[0].path.clone();
    app.folder = Some(folder);
    app.folder_asked = Some(path.join("unavailable"));
    let (tx, rx) = std::sync::mpsc::channel();
    app.folder_list = Some(rx);
    for _ in 0..100 {
        app.take_listing();
        app.open_neighbour(1);
        app.open_neighbour(-1);
    }
    assert!(app.current_path.is_none() && app.busy.is_none());
    // A failed scan makes the previous listing usable again.
    drop(tx);
    app.take_listing();
    assert!(app.folder_list.is_none());
    assert_eq!(app.folder.as_ref().unwrap().path, path);
    app.busy = Some("opening".into());
    press(&mut app, Key::ArrowRight);
    assert!(app.current_path.is_none());
    app.busy = None;
    press(&mut app, Key::ArrowRight);
    assert_eq!(app.current_path.as_ref(), Some(&first));
}

#[test]
fn a_shared_recipe_warning_waits_for_the_opened_files_folder() {
    let mut app = window();
    let ctx = app.ctx.clone();
    let old = worker::Scratch::new(&std::env::temp_dir()).unwrap();
    let new = worker::Scratch::new(&std::env::temp_dir()).unwrap();
    std::fs::write(old.0.join("grey.cr2"), []).unwrap();
    std::fs::write(new.0.join("grey.cr3"), []).unwrap();
    let mut session = worker::grey_session();
    session.path = new.0.join("grey.nef");
    std::fs::write(&session.path, []).unwrap();
    app.folder = Some(Folder::scan(&old.0, app.sort, 1).unwrap());
    app.folder_generation = 2;
    app.folder_asked = Some(new.0.clone());
    let (tx, rx) = std::sync::mpsc::channel();
    app.folder_list = Some(rx);
    app.current_path = Some(session.path.clone());
    app.held_open = Some(Event::Opened(Arc::new(session)));
    app.handle_events(&ctx);
    assert!(!app.log.iter().any(|s| s.contains("share one recipe")), "{:?}", app.log);

    tx.send(browser::Listed {
        generation: 2,
        asked: new.0.clone(),
        path: new.0.clone(),
        result: Folder::scan(&new.0, app.sort, 2),
    })
    .unwrap();
    app.handle_events(&ctx);
    let warnings: Vec<_> = app.log.iter().filter(|s| s.contains("share one recipe")).collect();
    assert_eq!(warnings.len(), 1);
    assert!(warnings[0].contains("grey.cr3"));
    assert!(!app.shared_recipe_owed);
}

#[test]
fn the_save_dialog_owns_the_arrow_key_even_on_its_opening_frame() {
    let mut app = with_negative();
    let ctx = app.ctx.clone();
    let dir = worker::Scratch::new(&std::env::temp_dir()).unwrap();
    std::fs::write(dir.0.join("next.nef"), []).unwrap();
    app.folder = Some(Folder::scan(&dir.0, app.sort, 1).unwrap());
    app.current_path = app.developed_path().map(Path::to_owned);
    app.recipe_baseline = app.recipe_for_file();
    let mut input = egui::RawInput::default();
    input.events.push(egui::Event::Key {
        key: egui::Key::ArrowRight,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    });
    let mut output = ctx.run_ui(input, |_| {
        app.handle_dialog(&ctx);
        app.dialog.config_mut().initial_directory = dir.0.clone();
        app.dialog.save_file();
        assert!(app.dialog_is_open() && !app.dialog_up);
        app.browse_keys(&ctx);
        assert_eq!(app.current_path.as_deref(), app.developed_path());
        assert!(app.busy.is_none() && app.pending_leave.is_none());
    });
    output.textures_delta.clear();
}

fn with_negative() -> App {
    let mut app = window();
    app.session = Some(Arc::new(worker::grey_session()));
    app.reset(true);
    app.note_peak_source();
    app
}

#[test]
fn darkroom_switch_is_session_only_and_never_edits_the_negative() {
    let mut app = with_negative();
    let recipe = app.recipe_for_file();
    let xtrans = app.xtrans_card;
    assert!(!app.preview_card);
    let ctx = app.ctx.clone();
    let mut panel = |events| {
        let input = egui::RawInput { events, ..Default::default() };
        let mut output = ctx.run_ui(input, |ui| app.preview_card_box(ui));
        output.textures_delta.clear();
        output.shapes
    };
    let pos = panel(vec![])
        .iter()
        .find_map(|s| match &s.shape {
            egui::Shape::Text(t) if t.galley.text().starts_with("Darkroom preview") => {
                Some(t.pos + Vec2::splat(3.0))
            }
            _ => None,
        })
        .expect("preview toggle");
    panel(vec![InputEvent::PointerMoved(pos)]);
    for pressed in [true, false] {
        panel(vec![InputEvent::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        }]);
    }
    assert!(app.preview_card);
    assert_eq!(app.xtrans_card, xtrans);
    assert_eq!(app.recipe_for_file(), recipe);
    assert_eq!(app.picture_gen, app.generation + 1);
    assert!(app.last_view.is_none());
    assert!(!window().preview_card);
}

#[cfg(feature = "ports")]
fn panel_text(shapes: &[egui::epaint::ClippedShape]) -> Vec<String> {
    shapes
        .iter()
        .filter_map(|s| match &s.shape {
            egui::Shape::Text(t) => Some(t.galley.text().to_owned()),
            _ => None,
        })
        .collect()
}

#[cfg(feature = "ports")]
fn panel_pos(shapes: &[egui::epaint::ClippedShape], label: &str) -> Pos2 {
    shapes
        .iter()
        .find_map(|s| match &s.shape {
            egui::Shape::Text(t) if t.galley.text() == label => Some(t.pos + Vec2::splat(3.0)),
            _ => None,
        })
        .unwrap_or_else(|| panic!("missing panel label: {label}"))
}

#[cfg(feature = "ports")]
fn analysis_frame(app: &mut App, events: Vec<InputEvent>) -> Vec<egui::epaint::ClippedShape> {
    let input = egui::RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(420., 1400.))),
        events,
        ..Default::default()
    };
    let ctx = app.ctx.clone();
    let mut output = ctx.run_ui(input, |ui| app.analysis_panel(ui));
    output.textures_delta.clear();
    output.shapes
}

#[cfg(feature = "ports")]
fn click_panel(app: &mut App, pos: Pos2) {
    analysis_frame(app, vec![InputEvent::PointerMoved(pos)]);
    for pressed in [true, false] {
        analysis_frame(
            app,
            vec![InputEvent::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            }],
        );
    }
}

#[cfg(feature = "ports")]
#[test]
fn development_is_a_form_and_the_preview_card_sits_beside_the_preview() {
    let mut app = with_negative();
    app.help = false;
    let closed = panel_text(&analysis_frame(&mut app, vec![]));
    assert!(closed.iter().any(|t| t.starts_with("Darkroom preview")), "closed panel texts: {closed:?}");
    assert!(!closed.iter().any(|t| t == "AMaZE demosaic" || t == "chroma noise"));
    let development = panel_pos(&analysis_frame(&mut app, vec![]), "Development");
    click_panel(&mut app, development);
    for _ in 0..8 {
        analysis_frame(&mut app, vec![]);
    }
    let open = panel_text(&analysis_frame(&mut app, vec![]));
    for label in [
        "Reading",
        "Separation",
        "Demosaic",
        "Film negative",
        "White balance",
        "Reduce colour noise",
        "Apply",
        "Apply recomputes",
    ] {
        assert!(open.iter().any(|t| t == label), "missing {label} in {open:?}");
    }
    assert!(!open.iter().any(|t| t == "AMaZE demosaic" || t == "chroma noise" || t == "card"));
    assert!(open.iter().any(|t| t == "grey card"));
    assert!(!app.bayer_amaze);
    let demosaic = panel_pos(&analysis_frame(&mut app, vec![]), "Demosaic");
    click_panel(&mut app, demosaic);
    assert!(app.bayer_amaze);
    assert!(!app.bayer_rcd && !app.bayer_lmmse && !app.bayer_dcb && !app.bayer_dht);
    assert!(!app.pixel_sharp);
}

fn toolbar_text(shapes: &[egui::epaint::ClippedShape], label: &str) -> Rect {
    shapes
        .iter()
        .find_map(|s| match &s.shape {
            egui::Shape::Text(t) if t.pos.y < 65. && t.galley.text() == label => {
                Some(Rect::from_min_size(t.pos, t.galley.size()))
            }
            _ => None,
        })
        .unwrap_or_else(|| panic!("missing toolbar label: {label}"))
}

#[test]
fn brush_exposure_fits_the_smallest_window() {
    let mut app = with_negative();
    frame(&mut app, vec![]);
    app.arm_burn();
    app.brush.set_stops(4.0);
    for width in [820., 900., 1024., 1030., 1360.] {
        let shapes = frame_at_width(&mut app, vec![], width);
        let value = toolbar_text(&shapes, "+4.00").union(toolbar_text(&shapes, " EV"));
        let clear = toolbar_text(&shapes, if width <= 1024. { "Clear" } else { "Clear strokes" });
        assert!(clear.right() < width && value.right() + 14. < clear.left(), "{width}: {value:?} {clear:?}");
    }
}

#[test]
fn brush_strength_can_be_set_without_a_wheel_before_and_during_paint() {
    let mut app = with_negative();
    frame(&mut app, vec![]);
    app.sharpen_at = Some([0.5, 0.5]);
    app.arm_burn();
    assert!(app.dress().cross.is_none());
    let choose = |app: &mut App, label| {
        let pos = toolbar_text(&frame(app, vec![]), label).center();
        click(app, pos);
    };
    choose(&mut app, "Dodge");
    assert_eq!(app.brush.stops(), -0.25);
    choose(&mut app, "Paint");
    assert!(app.burn_locked);
    let first = app.brush.hand_stroke(vec![[0.4, 0.3]]);
    app.edit.recipe.burns.push(first.clone());
    choose(&mut app, "Burn");
    assert_eq!(app.brush.stops(), 0.25);
    choose(&mut app, "+0.25");
    frame(&mut app, vec![InputEvent::Text("-0,75".into())]);
    press(&mut app, Key::Enter);
    assert_eq!(app.brush.stops(), -0.75);
    assert!(!text_edit_focused(&app.ctx));
    assert!(app.burn_locked);
    choose(&mut app, "Card");
    assert_eq!(app.brush.stops(), 0.5);
    choose(&mut app, "Dodge");
    assert_eq!(app.brush.stops(), -0.5);
    choose(&mut app, "Hand");
    assert_eq!(app.brush.stops(), -0.75);
    let shapes = frame(&mut app, vec![]);
    let value = toolbar_text(&shapes, "-0.75");
    let burn = toolbar_text(&shapes, "Burn");
    // Press on the positive half of the slider with the brush locked.
    click(&mut app, Pos2::new(value.left() - 40., burn.center().y));
    assert!(app.brush.stops() > 0.0 && app.burn_locked);
    let higher = app.brush.stops();
    click(&mut app, Pos2::new(value.left() - 60., burn.center().y));
    let middle = app.brush.stops();
    click(&mut app, Pos2::new(value.left() - 80., burn.center().y));
    assert!((higher - 2. * middle + app.brush.stops()).abs() <= 0.02);
    assert_eq!(app.edit.recipe.burns, [first]);
    app.close_burn();
    assert_eq!(app.dress().cross, Some([0.5, 0.5]));
}

#[test]
fn free_crop_keeps_the_draft_and_round_trips_through_rotation_and_print() {
    for turn in 0..4 {
        let mut app = with_negative();
        app.edit.recipe.quarter_turns = turn;
        app.arm_crop();
        app.choose_frame(PaperFormat::Film645, false);
        let (film, w, h) = app.turned_window().unwrap();
        let expected = if w < h { "4.5×6" } else { "6×4.5" };
        assert_eq!(app.frame_label(PaperFormat::Film645, false), expected);
        assert_eq!(film.w.max(film.h) * 3, film.w.min(film.h) * 4);
        app.choose_frame(PaperFormat::Free, false);
        assert_eq!(app.turned_window().unwrap().0, film);
        let adjusted = moved_crop(film, CropHit::Left, 3, 6, w, h, None);
        app.store_turned(adjusted);
        assert_eq!(app.turned_window().unwrap().0, adjusted);
        app.apply_crop();
        assert_eq!(app.print_recipe().crop, Some(adjusted));
        app.arm_crop();
        assert_eq!(app.crop_format, PaperFormat::Free);
        assert_eq!(app.turned_window().unwrap().0, adjusted);
        app.set_draft_angle(8.0);
        let (straight, sw, sh) = app.turned_window().unwrap();
        assert!((straight.w as f64 - adjusted.w as f64 * sw as f64 / w as f64).abs() <= 0.5);
        assert!((straight.h as f64 - adjusted.h as f64 * sh as f64 / h as f64).abs() <= 0.5);
        app.close_crop();
        assert_eq!(app.print_recipe().crop, Some(adjusted));
    }
}

#[test]
fn a_late_preview_cannot_restore_a_picture_released_for_a_failed_open() {
    let mut app = with_negative();
    let ctx = app.ctx.clone();
    app.request_preview_if_needed();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    let late = loop {
        assert!(std::time::Instant::now() < deadline);
        if let Some(r) = app.preview.poll().into_iter().find(|r| r.image.is_some()) {
            break r;
        }
        std::thread::yield_now();
    };
    app.current_path = Some("next.nef".into());
    app.release_session("for another negative".into());
    app.picture_gone_if_released();
    app.accept_preview(&ctx, late);
    assert!(app.session.is_none() && app.texture.is_none() && app.shown_picture.is_none());
}

#[test]
fn a_late_print_box_cannot_land_on_a_new_negative() {
    let mut app = with_negative();
    let ctx = app.ctx.clone();
    app.shown_picture = app.shared_picture();
    app.ensure_loupe_point();
    app.loupe_px = 64;
    app.request_loupe();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    let late = loop {
        assert!(std::time::Instant::now() < deadline);
        if let Some(r) = app.loupe.poll() {
            break r;
        }
        std::thread::yield_now();
    };
    assert!(!late.image.gray.is_empty());
    let mut next = worker::grey_session();
    next.path = "next.nef".into();
    app.current_path = Some(next.path.clone());
    app.held_open = Some(Event::Opened(Arc::new(next)));
    app.handle_events(&ctx);
    app.accept_loupe(&ctx, late);
    assert!(app.loupe_tex.is_none() && app.held_loupe.is_none());
}

#[test]
fn a_failed_preview_does_not_leave_another_photo_on_stage_or_restart_every_frame() {
    let mut app = with_negative();
    let ctx = app.ctx.clone();
    app.texture = Some(ctx.load_texture(
        "previous",
        ColorImage::filled([2, 2], Color32::WHITE),
        TextureOptions::LINEAR,
    ));
    app.hold_dress();
    worker::REFUSE_SPAWN.set(true);
    app.preview = Preview::spawn(ctx.clone());
    app.request_preview_if_needed();
    worker::REFUSE_SPAWN.set(false);
    let generation = app.generation;
    for _ in 0..100 {
        app.handle_events(&ctx);
        app.request_preview_if_needed();
    }
    assert!(app.texture.is_none() && app.held_dress.is_none());
    assert_eq!(generation, app.generation);
    app.last_view = None;
    app.request_preview_if_needed();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while app.texture.is_none() {
        assert!(std::time::Instant::now() < deadline);
        app.handle_events(&ctx);
        std::thread::yield_now();
    }
    assert_eq!(app.texture_of, app.session.as_ref().map(|s| s.id));
    assert_eq!(app.generation, generation + 1);
}

fn wait_for_peak(app: &mut App) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    assert!(app.peak_measure.is_some());
    while app.peak_measure.is_some() {
        assert!(std::time::Instant::now() < deadline);
        app.poll_peak();
        std::thread::yield_now();
    }
}

#[test]
fn a_late_measurement_neither_changes_the_print_nor_replaces_manual_sharpening() {
    let mut app = with_negative();
    let ctx = app.ctx.clone();
    let baseline = app.recipe_baseline.clone();
    app.start_peak_tune(&ctx);
    app.edit.recipe.place += 0.5;
    let edited = app.edit.recipe.clone();
    wait_for_peak(&mut app);
    assert!(app.peak_arm && app.peak_measured.is_none());
    assert_eq!(app.recipe_baseline, baseline);
    assert_eq!(app.edit.recipe, edited);

    app.start_peak_tune(&ctx);
    app.edit.recipe.border_mm = 5.0;
    app.edit.recipe.peak.radius = 1.75;
    app.edit.recipe.peak.amount = 0.75;
    app.peak_held = true;
    let manual = app.edit.recipe.clone();
    wait_for_peak(&mut app);
    assert!(!app.peak_arm && app.peak_measured.is_some());
    assert_eq!(app.edit.recipe, manual);
    assert_eq!(app.recipe_baseline, baseline);
    app.start_peak_tune(&ctx);
    assert!(app.peak_measure.is_none());
}

#[test]
fn a_measurement_tracks_the_negative_mix_and_framing() {
    let mut app = with_negative();
    let inputs = app.peak_inputs(app.session.as_ref().unwrap(), &app.print_recipe());
    assert!(app.peak_current(&inputs));
    app.edit.recipe.quarter_turns = 1;
    assert!(!app.peak_current(&inputs));
    app.edit.recipe.quarter_turns = 0;
    app.edit.recipe.crop = Some(CropRect { x: 1, y: 1, w: 20, h: 16 });
    assert!(!app.peak_current(&inputs));
    app.edit.recipe.crop = None;
    app.edit.weights = Weights { r: 1., g: 0., b: 0. };
    assert!(!app.peak_current(&inputs));
    app.edit.weights = inputs.weights;
    assert!(app.peak_current(&inputs));
    app.session = Some(Arc::new(worker::grey_session()));
    assert!(!app.peak_current(&inputs));
}

fn brush() -> Spot {
    Spot::stroke(spot::DIAMETER_LIMIT, vec![[0.5, 0.5]], false)
}

#[test]
fn undo_overtakes_a_brush_waiting_for_the_planes() {
    let mut app = with_negative();
    let ctx = app.ctx.clone();
    app.start_peak_tune(&ctx);
    app.edit.recipe.spots.push(brush());
    app.history.commit(&app.edit);
    app.poll_peak();
    app.start_peak_tune(&ctx);
    assert!(app.peak_measure.is_none() && app.peak_arm);
    let held = app.session.clone().unwrap();
    let id = held.id;
    let spots = app.edit.recipe.spots.clone();
    let change = held.spot_change(&spots).unwrap();
    app.spot_plan = Some(SpotPlan { session: id, spots, change: Ok(change), ms: 0 });
    app.sync_spots(&ctx);
    assert!(app.spot_plan.is_some());
    app.undo();
    drop(held);
    app.sync_spots(&ctx);
    assert!(app.spot_plan.is_none() && app.spot_sent.is_none());
    assert!(app.session.as_ref().unwrap().spots.list().is_empty());
    assert_eq!(app.session.as_ref().unwrap().id, id);
    app.start_peak_tune(&ctx);
    wait_for_peak(&mut app);
    assert!(app.peak_measured.is_some());
}

#[test]
fn a_failed_brush_stops_both_waiting_and_new_exports_without_a_retry_loop() {
    let mut app = with_negative();
    let ctx = app.ctx.clone();
    let dir = worker::Scratch::new(&std::env::temp_dir()).unwrap();
    let path = dir.0.join("print.jpg");
    std::fs::write(&path, b"existing print").unwrap();
    app.edit.recipe.spots.push(brush());
    app.history.commit(&app.edit);
    app.export_now(path.clone());
    assert!(app.export_waiting.is_some());
    worker::REFUSE_SPAWN.set(true);
    app.spotter = Spotter::spawn(ctx.clone());
    app.sync_spots(&ctx);
    worker::REFUSE_SPAWN.set(false);
    for _ in 0..100 {
        app.sync_spots(&ctx);
        assert!(app.spots_failed() && app.spot_sent.is_none() && app.busy.is_none());
    }
    assert!(app.export_waiting.is_none());
    app.export_now(path.clone());
    assert!(app.busy.is_none() && !app.heavy.writing());
    assert_eq!(std::fs::read(&path).unwrap(), b"existing print");
    app.undo();
    app.sync_spots(&ctx);
    assert!(!app.spots_differ() && app.spot_refused.is_none());

    // Retrying after recovery should complete a real JPEG export.
    app.redo();
    app.export_now(path.clone());
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while app.busy.is_some() {
        assert!(std::time::Instant::now() < deadline);
        app.handle_events(&ctx);
        app.sync_spots(&ctx);
        std::thread::yield_now();
    }
    assert!(!app.spots_differ() && app.export_waiting.is_none());
    assert_eq!(image::image_dimensions(path).unwrap(), (40, 24));
}
