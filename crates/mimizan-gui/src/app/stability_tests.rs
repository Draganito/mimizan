//! Exercise whole window transitions without a native window, the user's
//! settings file or timers to make a worker finish in a particular order.
use super::*;
use crate::worker;

fn window() -> App {
    let mut app = App::with_settings(&egui::Context::default(), &Persisted::default(), true);
    app.screenshot_to = None;
    app
}

#[test]
fn the_strip_cannot_open_an_old_frame_while_a_folder_is_being_read() {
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
    assert!(app.current_path.is_none() && app.busy.is_none() && !app.scroll_to_selected);
    // A failed scan makes the previous listing usable again.
    drop(tx);
    app.take_listing();
    assert!(app.folder_list.is_none());
    assert_eq!(app.folder.as_ref().unwrap().path, path);
    app.open_neighbour(1);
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
        app.strip_keys(&ctx);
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
