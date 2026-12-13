//! Captured menu targets, confirmation and live document authority.

use crate::app::App;
use crate::context_menu::{ContextTarget, message_for};
use crate::message::Msg;
use crate::model::SidebarTab;

pub(crate) fn menu_messages(app: &App, label: &str) -> Vec<Msg> {
    let mut sim = iced_test::Simulator::with_size(
        Default::default(),
        iced::Size::new(1400.0, 900.0),
        app.view(),
    );
    sim.click(label).expect("menu command is clickable");
    sim.into_messages().collect()
}

const DESKTOP_W: f32 = 1400.0;
const DESKTOP_H: f32 = 900.0;

fn fresh_annotation_root() -> std::path::PathBuf {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "reader-app-ctxmenu-annotations-{}-{:?}-{}",
        std::process::id(),
        std::thread::current().id(),
        n
    ));
    std::fs::create_dir_all(&dir).expect("annotation sandbox dir must be creatable");
    dir
}

fn app_with_annotations() -> App {
    crate::plumbing::persistence::set_thread_annotations_root(Some(fresh_annotation_root()));
    let (mut app, boot) = App::test_new();
    // Annotations stay unavailable until startup recovery settles on the blocking owner.
    for message in crate::app::drain_task(boot) {
        app.drive_pdf_mutation(message);
    }
    let _ = app.update(Msg::WindowResized(iced::Size::new(DESKTOP_W, DESKTOP_H)));

    let path = std::path::PathBuf::from("tests/fixtures/quiet-coast.epub");
    assert!(
        crate::plumbing::epub_support::load_epub(&path.to_string_lossy()).is_ok(),
        "the original EPUB fixture must load"
    );
    // Notes seeded before the annotation restore lands would be replaced by the empty set.
    app.drive_pdf_mutation(Msg::OpenPath(path));
    assert!(
        !app.model.annotations_loading,
        "the annotation restore landed"
    );
    for text in NOTE_TEXTS {
        let _ = app.seed_note_for_test(0, text);
    }
    let _ = app.update(Msg::SelectSidebarTab(SidebarTab::Annotations));
    let _ = app.update(Msg::WindowResized(iced::Size::new(DESKTOP_W, DESKTOP_H)));
    app
}

// Distinct bodies so each rendered row is found by its own text.
const NOTE_TEXTS: [&str; 3] = [
    "Zither remark alpha",
    "Zither remark beta",
    "Zither remark gamma",
];

fn annotation_ids(app: &App) -> Vec<u64> {
    app.model()
        .annotations
        .annotations
        .iter()
        .map(|a| a.id)
        .collect()
}

// Committed fixtures, so the `Open` row is offered; distinct stamps fix the rendered order.
fn app_on_pdf() -> (App, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!(
        "reader-page-menu-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("document.pdf");
    std::fs::copy(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/test-multipage.pdf"),
        &path,
    )
    .unwrap();
    let render = crate::pdf::render_pdf(&path.to_string_lossy(), None).unwrap();
    let (mut app, _) = App::test_new();
    app.model.file_path = Some(path.clone());
    app.model.file_name = "document.pdf".to_string();
    app.model.screen = crate::model::Screen::Reading;
    let _ = app.finish_pages(
        path,
        render.pages,
        render.total_pages,
        render.extents,
        render.text,
    );
    app.window_width = DESKTOP_W;
    app.window_height = DESKTOP_H;
    (app, dir)
}

fn page_actions(app: &App, page: usize) -> Vec<crate::context_menu::ContextAction> {
    crate::context_menu::items_for(&ContextTarget::Page(page), &app.model)
}
