use super::*;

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
