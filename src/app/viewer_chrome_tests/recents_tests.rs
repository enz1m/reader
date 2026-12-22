use super::*;

#[test]
fn remove_from_recents_drops_the_book_and_persists_it() {
    let dir = tmpdir("recents");
    let resolver = crate::app::test_xdg_resolver(&dir);
    let book = dir.join("b.pdf");
    std::fs::write(&book, b"%PDF-1.4\n").unwrap();

    let (mut app, _t) = App::test_new();
    app.enable_persist(resolver.clone());
    persistence::set_progress(
        std::sync::Arc::make_mut(&mut app.model.app_state),
        &book.to_string_lossy(),
        persistence::ProgressRecord {
            page: 0,
            title: "B".to_string(),
            format: "pdf".to_string(),
            ..Default::default()
        },
    );
    super::refresh_projection(&mut app.model);
    assert_eq!(app.model.recents.len(), 1);

    let _ = app.update(Msg::RemoveFromRecents(book.to_string_lossy().into_owned()));
    assert!(app.model.recents.is_empty(), "the card is gone");

    let reloaded = persistence::load_state_with_resolver(&resolver);
    assert!(
        persistence::get_progress(&reloaded, &book.to_string_lossy()).is_none(),
        "the removal must survive a restart"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn choosing_unavailable_library_file_again_carries_over_progress() {
    let dir = tempfile::tempdir().unwrap();
    let wrong_file = dir.path().join("other-book.pdf");
    let same_file = dir.path().join("reopened.pdf");
    std::fs::write(&wrong_file, b"%PDF-1.4\n").unwrap();
    std::fs::write(&same_file, b"%PDF-1.4\n").unwrap();
    let old_path = "/run/user/1000/doc/expired/reopened.pdf".to_string();

    let mut app = App::test_new_settled();
    let state = std::sync::Arc::make_mut(&mut app.model.app_state);
    state.files.insert(
        old_path.clone(),
        persistence::ProgressRecord {
            page: 7,
            total: 20,
            title: "Field Notes".to_string(),
            format: "pdf".to_string(),
            reading_time_secs: Some(420),
            ..Default::default()
        },
    );

    app.pending_reopen_carryover = Some((old_path.clone(), wrong_file.clone()));
    app.complete_reopen_carryover(&wrong_file);
    let wrong_key = persistence::canonical_key(&wrong_file.to_string_lossy());
    assert!(app.model.app_state.files.contains_key(&old_path));
    assert!(!app.model.app_state.files.contains_key(&wrong_key));

    app.pending_reopen_carryover = Some((old_path.clone(), same_file.clone()));
    let _ = app.finish_document_load(
        same_file.clone(),
        Format::Pdf,
        LoadOutcome::Error("broken".into()),
    );
    assert!(app.model.app_state.files.contains_key(&old_path));

    app.pending_reopen_carryover = Some((old_path.clone(), same_file.clone()));
    app.complete_reopen_carryover(&same_file);
    let new_key = persistence::canonical_key(&same_file.to_string_lossy());
    assert!(
        !app.model.app_state.files.contains_key(&old_path),
        "stale unavailable path should be removed"
    );
    let carried = app
        .model
        .app_state
        .files
        .get(&new_key)
        .expect("carried progress");
    assert_eq!(carried.page, 7);
    assert_eq!(carried.reading_time_secs, Some(420));
}
