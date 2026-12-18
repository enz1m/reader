//! Reading and editing workflows through rendered application views.

use crate::app::App;
use crate::message::Msg;

// Wide enough that `enz_navigation_split_view` lays the sidebar inline and the titlebar
// shows its full control set.
const DESKTOP_W: f32 = 1400.0;
const DESKTOP_H: f32 = 900.0;

fn fresh_annotation_root() -> std::path::PathBuf {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "reader-app-render-annotations-{}-{:?}-{}",
        std::process::id(),
        std::thread::current().id(),
        n
    ));
    std::fs::create_dir_all(&dir).expect("annotation sandbox dir must be creatable");
    dir
}

fn app() -> App {
    crate::plumbing::persistence::set_thread_annotations_root(Some(fresh_annotation_root()));
    let mut app = App::test_new_settled();
    let _ = app.update(Msg::WindowResized(iced::Size::new(DESKTOP_W, DESKTOP_H)));
    app
}

mod pdf_selection_gesture;
