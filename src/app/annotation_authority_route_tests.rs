use super::*;
use crate::plumbing::persistence;

fn scratch(label: &str) -> PathBuf {
    let base = std::env::temp_dir().join(format!(
        "reader-app-3019-route-{label}-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).unwrap();
    base
}

fn copied_fixture(dir: &Path) -> PathBuf {
    let copy = dir.join("opened.pdf");
    std::fs::copy(
        crate::plumbing::persistence::fixtures_dir().join("test-multipage.pdf"),
        &copy,
    )
    .expect("the multipage PDF fixture must copy into the sandbox");
    copy
}

// Either override would short-circuit the resolver before the writability
// decision this route exercises.
fn booted(root: &Path) -> App {
    let (mut app, _task) = App::test_new();
    let _ = app.update(Msg::WindowResized(iced::Size::new(1440.0, 900.0)));
    app.enable_persist_with_data(
        crate::app::test_xdg_resolver(&root.join("state")),
        AppDataResolver::new(Some(root.join("data")), None::<PathBuf>),
    );
    assert!(app.annotations_root.is_none());
    assert!(
        crate::plumbing::persistence::thread_annotations_root().is_none(),
        "the capture seam must be inactive for a release-shaped route"
    );
    app
}

fn open(app: &mut App, path: &Path) {
    let mut pending = vec![Msg::OpenPath(path.to_path_buf())];
    for _ in 0..8 {
        if pending.is_empty() {
            return;
        }
        let mut next = Vec::new();
        for message in pending.drain(..) {
            next.extend(super::drain_task(app.update(message)));
        }
        pending = next;
    }
    panic!("opening the document never settled");
}

fn entry_names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

fn flush(app: &mut App) {
    let _ = app.update(Msg::FlushPersistence);
    let _ = app.drain_persistence_debt_for_test();
}

fn records(root: &Path) -> Vec<PathBuf> {
    let base = root.join("data").join("enzim-reader");
    std::fs::read_dir(&base)
        .map(|entries| {
            entries
                .filter_map(|entry| entry.ok())
                .map(|entry| entry.path())
                .filter(|path| {
                    path.file_name()
                        .is_some_and(|name| name.to_string_lossy().starts_with("annotations-"))
                })
                .collect()
        })
        .unwrap_or_default()
}

#[test]
fn notes_follow_a_moved_book_and_older_records_beside_it_are_merged_once() {
    let docs = scratch("moved-docs");
    let state = scratch("moved-state");
    let document = copied_fixture(&docs);
    let mut beside = persistence::empty_annotations("/elsewhere/opened.pdf");
    persistence::add_annotation(&mut beside, 1, "highlight", "beside the book", "aqua");
    let mut stray = persistence::empty_annotations("/elsewhere/opened.pdf");
    persistence::toggle_bookmark(&mut stray, 0, "Page 1");
    persistence::toggle_bookmark(&mut stray, 1, "Page 2");
    for (name, file) in [
        ("opened.pdf.annotations.json", &beside),
        (".xdp-opened.pdf.annotations.json.tmp-1-A1B2C3", &stray),
    ] {
        std::fs::write(
            docs.join(name),
            persistence::serialize_annotations_pretty(file).unwrap(),
        )
        .unwrap();
    }
    let names = entry_names(&docs);

    let mut app = booted(&state);
    open(&mut app, &document);
    assert_eq!(app.model.annotations.annotations.len(), 1);
    assert_eq!(app.model.annotations.bookmarks.len(), 2);
    flush(&mut app);
    persistence::remove_bookmark(std::sync::Arc::make_mut(&mut app.model.annotations), 1);
    let _ = app.seed_highlight_for_test(0, "added later", "yellow");
    flush(&mut app);
    assert_eq!(entry_names(&docs), names, "nothing changes beside the book");

    let moved = docs.join("renamed.pdf");
    std::fs::rename(&document, &moved).unwrap();
    std::fs::rename(
        docs.join("opened.pdf.annotations.json"),
        docs.join("renamed.pdf.annotations.json"),
    )
    .unwrap();
    let mut restarted = booted(&state);
    open(&mut restarted, &moved);
    let texts: Vec<&str> = restarted
        .model
        .annotations
        .annotations
        .iter()
        .map(|annotation| annotation.text.as_str())
        .collect();
    assert_eq!(texts, ["beside the book", "added later"]);
    let pages: Vec<usize> = restarted
        .model
        .annotations
        .bookmarks
        .iter()
        .map(|bookmark| bookmark.page)
        .collect();
    assert_eq!(pages, [0], "a deleted bookmark stays deleted");
    assert_eq!(records(&state).len(), 1);

    let _ = std::fs::remove_dir_all(&docs);
    let _ = std::fs::remove_dir_all(&state);
}
