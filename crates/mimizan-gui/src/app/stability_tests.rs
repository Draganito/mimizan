//! Exercise whole window transitions without a native window, the user's
//! settings file or timers to make a worker finish in a particular order.
use super::*;

fn window() -> App {
    let mut app = App::with_settings(&egui::Context::default(), &Persisted::default(), true);
    app.screenshot_to = None;
    app
}

#[test]
fn the_strip_cannot_open_an_old_frame_while_a_folder_is_being_read() {
    let mut app = window();
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/bayer/pixel/raw");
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
