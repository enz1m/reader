use super::*;
use crate::plumbing::epub_support::{EpubChapter, EpubLoadResult, EpubMetadata};
use crate::plumbing::persistence::{AppState, EpubProgressAnchor, ProgressRecord, set_progress};

fn chapter(index: usize, text: &str) -> EpubChapter {
    EpubChapter {
        title: format!("Chapter {}", index + 1),
        heading: format!("Chapter {}", index + 1),
        content_html: String::new(),
        plain_text: text.to_string(),
        index,
    }
}

fn epub(chapters: &[&str]) -> EpubLoadResult {
    EpubLoadResult {
        metadata: EpubMetadata::default(),
        chapters: chapters
            .iter()
            .enumerate()
            .map(|(index, text)| chapter(index, text))
            .collect(),
        toc: Vec::new(),
        footnotes: Vec::new(),
        footnote_refs: Vec::new(),
        chapter_links: Vec::new(),
    }
}

fn position_restore_requests(task: Task<Msg>) -> Vec<Msg> {
    let observed = super::task_observer::observe(task);
    assert!(observed.closes.is_empty());
    assert_eq!(observed.other_actions, 0);
    assert_eq!(
        observed.image_allocations,
        observed
            .messages
            .iter()
            .filter(|message| matches!(message, Msg::PageRasterAllocated { .. }))
            .count()
    );
    observed
        .messages
        .into_iter()
        .filter_map(|message| match message {
            request @ Msg::BeginPositionRestore { .. } => Some(request),
            Msg::NativePdfAnnotationsLoaded { .. }
            | Msg::PdfNavigationLoaded { .. }
            | Msg::PageRasterAllocated { .. }
            | Msg::Noop => None,
            message => panic!("unexpected document-startup message: {message:?}"),
        })
        .collect()
}

fn effect_count(task: Task<Msg>) -> usize {
    let observed = super::task_observer::observe(task);
    assert!(observed.closes.is_empty());
    assert_eq!(observed.other_actions, observed.widget_operations);
    assert!(
        observed
            .messages
            .iter()
            .all(|message| matches!(message, Msg::PageRasterAllocated { .. }))
    );
    observed.widget_operations
}

fn seed(app: &mut App, path: &Path, record: ProgressRecord) {
    let format = record.format.clone();
    let mut state = AppState::default();
    set_progress(&mut state, &path.to_string_lossy(), record);
    app.seed_app_state_for_test(state);
    app.model.file_path = Some(path.to_path_buf());
    app.model.file_name = services::file_name(path);
    app.model.format = if format.eq_ignore_ascii_case("epub") {
        Format::Epub
    } else if format.eq_ignore_ascii_case("cbz") {
        Format::Cbz
    } else {
        Format::Pdf
    };
}

fn page_bitmaps(count: usize) -> Vec<message::PageBitmap> {
    (0..count)
        .map(|index| message::PageBitmap {
            index,
            rgba: vec![0, 0, 0, 255],
            width: 1,
            height: 1,
        })
        .collect()
}

fn cbz_outcome(count: usize) -> LoadOutcome {
    LoadOutcome::Cbz(Box::new(plumbing::cbz_support::CbzLoadResult {
        entries: (0..count)
            .map(|index| plumbing::cbz_support::CbzPage {
                archive_name: format!("page-{index}.png"),
                extent: crate::raster::PageExtent {
                    width: 1,
                    height: 1,
                },
                encoded_bytes: 4,
            })
            .collect(),
        pages: page_bitmaps(count),
    }))
}

#[test]
fn pdf_and_epub_restore_the_persisted_reading_position() {
    {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("changed.pdf");
        std::fs::write(&path, b"fixture").unwrap();
        let (mut app, _task) = App::test_new();
        seed(
            &mut app,
            &path,
            ProgressRecord {
                page: 8,
                total: 9,
                format: "pdf".into(),
                ..Default::default()
            },
        );

        let task = app.update(Msg::DocumentLoaded {
            attempt: app.model.document_load_attempt,
            path: path.clone(),
            format: Format::Pdf,
            outcome: LoadOutcome::Pages {
                pages: page_bitmaps(3),
                total_pages: 3,
                extents: vec![
                    crate::raster::PageExtent {
                        width: 1,
                        height: 1
                    };
                    3
                ],
                text: vec![crate::pdf::PdfPageText::default(); 3],
            },
            identity: crate::plumbing::persistence::DocumentIdentity::default(),
        });

        assert_eq!(app.model.current_page, 2);
        assert!(app.model.pages_scroll_offset > 0.0);
        let generation = app.model.position_restore_generation;
        let target = app.model.pages_scroll_offset;
        let begin = position_restore_requests(task);
        assert_eq!(begin.len(), 1);
        let operation = app.update(begin.into_iter().next().unwrap());
        assert!(effect_count(operation) > 0);
        drop(app.update(Msg::PagesScrolled {
            generation,
            offset: target,
            viewport_height: 500.0,
            viewport_width: 0.0,
        }));
        assert_eq!(
            app.model.app_state.files[&persistence::canonical_key(&path.to_string_lossy())].page,
            2
        );
        assert_eq!(
            crate::live_feedback::announced(&app).as_deref(),
            Some("Reading position adjusted because the document changed.")
        );
    }
    {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("book.epub");
        std::fs::write(&path, b"fixture").unwrap();
        let (mut app, _task) = App::test_new();
        seed(
            &mut app,
            &path,
            ProgressRecord {
                page: 1,
                total: 2,
                format: "epub".into(),
                epub_view_mode: Some("scrolled".into()),
                epub_anchor: Some(EpubProgressAnchor {
                    paragraph: 1,
                    char_offset: 3,
                }),
                ..Default::default()
            },
        );

        let task = app.finish_document_load(
            path.clone(),
            Format::Epub,
            LoadOutcome::Epub(Box::new(epub(&[
                "cover",
                "first paragraph\nsecond paragraph continues",
            ]))),
            crate::plumbing::persistence::DocumentIdentity::default(),
        );

        assert_eq!(app.model.epub_current_chapter, 1);
        assert_eq!(
            app.model.epub_page_offset,
            "first paragraph\nsec".chars().count()
        );
        assert!(app.model.epub_scroll_fraction > 0.0);
        let expected_fraction = app.model.epub_scroll_fraction;
        let generation = app.model.position_restore_generation;
        let key = persistence::canonical_key(&path.to_string_lossy());
        drop(app.update(Msg::EpubScrolled {
            generation,
            fraction: 0.0,
            offset: 0.0,
            viewport_height: 0.0,
        }));
        assert_eq!(
            app.model.app_state.files[&key].epub_anchor,
            Some(EpubProgressAnchor {
                paragraph: 1,
                char_offset: 3
            })
        );
        let begin = drain_task(task);
        assert_eq!(begin.len(), 1);
        let operation = app.update(begin.into_iter().next().unwrap());
        assert!(effect_count(operation) > 0);
        drop(app.update(Msg::EpubScrolled {
            generation,
            fraction: expected_fraction,
            offset: 0.0,
            viewport_height: 0.0,
        }));
        assert!(app.model.pending_position_restore.is_none());
        assert!(crate::live_feedback::announced(&app).is_none());

        drop(app.update(Msg::EpubScrolled {
            generation,
            fraction: 0.9,
            offset: 0.0,
            viewport_height: 0.0,
        }));
        let saved = app.model.app_state.files[&key]
            .epub_anchor
            .as_ref()
            .unwrap();
        assert_eq!(saved.paragraph, 1);
        assert!(saved.char_offset > 3);
    }
}

#[test]
fn changed_documents_and_user_navigation_supersede_saved_anchors() {
    {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("changed.epub");
        std::fs::write(&path, b"fixture").unwrap();
        let (mut app, _task) = App::test_new();
        seed(
            &mut app,
            &path,
            ProgressRecord {
                page: 9,
                total: 10,
                format: "epub".into(),
                epub_anchor: Some(EpubProgressAnchor {
                    paragraph: 8,
                    char_offset: 90,
                }),
                ..Default::default()
            },
        );

        let task = app.update(Msg::DocumentLoaded {
            attempt: app.model.document_load_attempt,
            path: path.clone(),
            format: Format::Epub,
            outcome: LoadOutcome::Epub(Box::new(epub(&["cover", "short\nlast"]))),
            identity: crate::plumbing::persistence::DocumentIdentity::default(),
        });

        assert_eq!(app.model.epub_current_chapter, 1);
        assert_eq!(app.model.epub_page_offset, "short\nlas".chars().count());
        let generation = app.model.position_restore_generation;
        let expected_fraction = app.model.epub_scroll_fraction;
        let begin = drain_task(task);
        assert_eq!(begin.len(), 1);
        let operation = app.update(begin.into_iter().next().unwrap());
        assert!(effect_count(operation) > 0);
        drop(app.update(Msg::EpubScrolled {
            generation,
            fraction: expected_fraction,
            offset: 0.0,
            viewport_height: 0.0,
        }));
        assert_eq!(
            app.model.app_state.files[&persistence::canonical_key(&path.to_string_lossy())]
                .epub_anchor,
            Some(EpubProgressAnchor {
                paragraph: 1,
                char_offset: 3
            })
        );
        assert_eq!(
            crate::live_feedback::announced(&app).as_deref(),
            Some("Reading position adjusted because the document changed.")
        );
    }
    {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("user-scroll.cbz");
        std::fs::write(&path, b"fixture").unwrap();
        let (mut app, _task) = App::test_new();
        seed(
            &mut app,
            &path,
            ProgressRecord {
                page: 1,
                total: 2,
                format: "cbz".into(),
                ..Default::default()
            },
        );
        let startup = app.finish_document_load(path.clone(), Format::Cbz, cbz_outcome(2), crate::plumbing::persistence::DocumentIdentity::default());
        let restore_generation = app.model.position_restore_generation;
        let key = persistence::canonical_key(&path.to_string_lossy());
        let begin = drain_task(startup);
        let operation = app.update(begin.into_iter().next().unwrap());
        assert!(effect_count(operation) > 0);
        let stale_target = app.model.pages_scroll_offset;

        drop(app.update(Msg::PagesScrolled {
            generation: restore_generation,
            offset: 10.0,
            viewport_height: 100.0,
            viewport_width: 0.0,
        }));
        assert!(app.model.pending_position_restore.is_none());
        assert_ne!(app.model.position_restore_generation, restore_generation);
        assert_eq!(app.model.current_page, 0);
        assert_eq!(app.model.app_state.files[&key].page, 0);
        assert_eq!(
            crate::view::shell::indicator_text(&app.model),
            "Page 1 of 2"
        );

        drop(app.update(Msg::PagesScrolled {
            generation: restore_generation,
            offset: stale_target,
            viewport_height: 100.0,
            viewport_width: 2048.0,
        }));
        assert_eq!(app.model.current_page, 0);
        assert_eq!(app.model.app_state.files[&key].page, 0);
        assert_eq!(app.model.pages_viewport_width, 0.0);
    }
}

#[test]
fn reopening_reexported_pdf_and_epub_restores_saved_position_and_settings() {
    let (mut app, _task) = App::test_new();
    let old_pdf = PathBuf::from("/run/flatpak/doc/1111/guide.pdf");
    let new_pdf = PathBuf::from("/run/flatpak/doc/2222/guide.pdf");
    let pdf_identity = crate::plumbing::persistence::DocumentIdentity {
        host_path: Some("/home/user/Documents/guide.pdf".into()),
        content_hash: Some("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa".into()),
    };
    set_progress(
        std::sync::Arc::make_mut(&mut app.model.app_state),
        &old_pdf.to_string_lossy(),
        ProgressRecord {
            page: 2,
            total: 3,
            title: "Guide".into(),
            format: "pdf".into(),
            reading_time_secs: Some(95),
            host_path: pdf_identity.host_path.clone(),
            content_hash: pdf_identity.content_hash.clone(),
            ..Default::default()
        },
    );

    app.model.file_path = Some(new_pdf.clone());
    app.model.file_name = "guide.pdf".into();
    let _ = app.update(Msg::DocumentLoaded {
        attempt: app.model.document_load_attempt,
        path: new_pdf.clone(),
        format: Format::Pdf,
        outcome: LoadOutcome::Pages {
            pages: page_bitmaps(3),
            total_pages: 3,
            extents: vec![
                crate::raster::PageExtent {
                    width: 1,
                    height: 1,
                };
                3
            ],
            text: vec![crate::pdf::PdfPageText::default(); 3],
        },
        identity: pdf_identity,
    });
    assert_eq!(app.model.current_page, 2, "re-exported PDF must restore saved page");

    // Now verify EPUB re-export restores chapter, anchor, font, theme, and reading time.
    let old_epub = PathBuf::from("/run/flatpak/doc/3333/novel.epub");
    let new_epub = PathBuf::from("/run/flatpak/doc/4444/novel.epub");
    let epub_identity = crate::plumbing::persistence::DocumentIdentity {
        host_path: Some("/home/user/Books/novel.epub".into()),
        content_hash: Some("bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb".into()),
    };
    set_progress(
        std::sync::Arc::make_mut(&mut app.model.app_state),
        &old_epub.to_string_lossy(),
        ProgressRecord {
            page: 1,
            total: 2,
            title: "Novel".into(),
            format: "epub".into(),
            epub_font_size: Some(22),
            epub_line_spacing: Some(1.8),
            epub_theme: Some("sepia".into()),
            epub_view_mode: Some("scrolled".into()),
            epub_anchor: Some(EpubProgressAnchor {
                paragraph: 1,
                char_offset: 3,
            }),
            reading_time_secs: Some(180),
            host_path: epub_identity.host_path.clone(),
            content_hash: epub_identity.content_hash.clone(),
            ..Default::default()
        },
    );
    app.model.reset_document();
    app.model.file_path = Some(new_epub.clone());
    app.model.file_name = "novel.epub".into();
    let _ = app.update(Msg::DocumentLoaded {
        attempt: app.model.document_load_attempt,
        path: new_epub.clone(),
        format: Format::Epub,
        outcome: LoadOutcome::Epub(Box::new(epub(&["cover", "first\nsecond"]))),
        identity: epub_identity,
    });
    assert_eq!(app.model.epub_current_chapter, 1, "re-exported EPUB must restore chapter");
    assert_eq!(app.model.epub_font_size, 22, "re-exported EPUB must restore font size");
    assert_eq!(app.model.reading_theme.id(), "sepia", "re-exported EPUB must restore theme");
    app.save_position();
    assert!(
        app.model.app_state.files.contains_key(&crate::plumbing::persistence::canonical_key(&old_epub.to_string_lossy()))
            && app.model.app_state.files.contains_key(&crate::plumbing::persistence::canonical_key(&new_epub.to_string_lossy())),
        "duplicate keys stay intact until merged annotations are durably saved"
    );
    let saved_epub = &app.model.app_state.files[&crate::plumbing::persistence::canonical_key(&new_epub.to_string_lossy())];
    assert!(saved_epub.reading_time_secs.unwrap_or(0) >= 180, "reading time must be preserved");
}


#[test]
fn refused_open_never_starts_dedup_or_removes_duplicates() {
    let (mut app, _task) = App::test_new();
    let old_pdf = PathBuf::from("/run/flatpak/doc/1111/secret.pdf");
    let new_pdf = PathBuf::from("/run/flatpak/doc/2222/secret.pdf");
    let identity = crate::plumbing::persistence::DocumentIdentity {
        host_path: Some("/home/user/Documents/secret.pdf".into()),
        content_hash: Some("cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc".into()),
    };
    set_progress(
        std::sync::Arc::make_mut(&mut app.model.app_state),
        &old_pdf.to_string_lossy(),
        ProgressRecord {
            page: 5,
            total: 10,
            title: "Secret".into(),
            format: "pdf".into(),
            host_path: identity.host_path.clone(),
            content_hash: identity.content_hash.clone(),
            ..Default::default()
        },
    );
    app.model.file_path = Some(new_pdf.clone());
    let _ = app.update(Msg::DocumentLoaded {
        attempt: app.model.document_load_attempt,
        path: new_pdf,
        format: Format::Pdf,
        outcome: LoadOutcome::Refused("Access refused".into()),
        identity,
    });
    assert!(app.pending_dedup.is_none(), "refused open must not start dedup");
    assert_eq!(app.model.app_state.files.len(), 1);
    assert!(app.model.app_state.files.contains_key("/run/flatpak/doc/1111/secret.pdf"));
}

#[test]
fn user_highlight_added_while_merge_runs_is_preserved_and_write_error_keeps_everything() {
    let dir = tempfile::tempdir().unwrap();
    let cfg = dir.path().join("cfg");
    let state_dir = dir.path().join("state");
    let cache = dir.path().join("cache");
    let data = dir.path().join("data");
    let ann_root = dir.path().join("ann");
    for d in [&cfg, &state_dir, &cache, &data, &ann_root] {
        std::fs::create_dir_all(d).unwrap();
    }
    let resolver = enzui_iced_core::persist::XdgResolver::new(
        Some(cfg),
        Some(state_dir),
        Some(cache),
        Some(dir.path().to_path_buf()),
    );
    let data_resolver = enzui_iced_core::app_data::AppDataResolver::new(
        Some(data),
        Some(dir.path().to_path_buf()),
    );

    let old_pdf = dir.path().join("old_guide.pdf");
    let new_pdf = dir.path().join("new_guide.pdf");
    std::fs::write(&old_pdf, b"%PDF-1.4 shared").unwrap();
    std::fs::write(&new_pdf, b"%PDF-1.4 shared").unwrap();
    let old_key = crate::plumbing::persistence::canonical_key(&old_pdf.to_string_lossy());
    let new_key = crate::plumbing::persistence::canonical_key(&new_pdf.to_string_lossy());

    // Seed old duplicate's highlight on disk.
    let old_opened = crate::plumbing::persistence::open_annotations_authority_with_observer(
        &old_key,
        &resolver,
        &data_resolver,
        Some(&ann_root),
        None,
    );
    let old_sidecar = old_opened.authority.as_ref().unwrap().destination.clone();
    old_opened
        .store
        .save_blocking(&crate::plumbing::persistence::AnnotationsFile {
            version: 1,
            source_path: old_key.clone(),
            annotations: vec![crate::plumbing::persistence::Annotation {
                id: 1,
                page: 1,
                kind: "highlight".into(),
                text: "Old highlight".into(),
                color: "yellow".into(),
                created: "2026-12-21T10:00:00Z".into(),
                position: "rect:1;0.1,0.1,0.4,0.05".into(),
                style: "highlight".into(),
                note: String::new(),
                pdf_binding: None,
                quads: Vec::new(),
            }],
            next_id: 2,
            bookmarks: Vec::new(),
        })
        .unwrap();

    let identity = crate::plumbing::persistence::DocumentIdentity {
        host_path: Some("/home/user/Documents/guide.pdf".into()),
        content_hash: Some("dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd".into()),
    };

    let (mut app, _t) = App::test_new();
    app.enable_persist(resolver.clone());
    app.app_data_resolver = data_resolver.clone();
    app.annotations_root = Some(ann_root.clone());

    set_progress(
        std::sync::Arc::make_mut(&mut app.model.app_state),
        &old_key,
        ProgressRecord {
            page: 2,
            total: 3,
            title: "Guide".into(),
            format: "pdf".into(),
            host_path: identity.host_path.clone(),
            content_hash: identity.content_hash.clone(),
            ..Default::default()
        },
    );

    app.model.file_path = Some(new_pdf.clone());
    app.model.file_name = "new_guide.pdf".into();
    app.load_annotations_for_document(&new_pdf);

    // Open succeeds -> enters ReadingDuplicates stage.
    let _ = app.update(Msg::DocumentLoaded {
        attempt: app.model.document_load_attempt,
        path: new_pdf.clone(),
        format: Format::Pdf,
        outcome: LoadOutcome::Pages {
            pages: page_bitmaps(3),
            total_pages: 3,
            extents: vec![crate::raster::PageExtent { width: 1, height: 1 }; 3],
            text: vec![crate::pdf::PdfPageText::default(); 3],
        },
        identity: identity.clone(),
    });
    assert!(app.pending_dedup.is_some());

    // User adds a brand-new highlight while the duplicate sidecar read is still in flight!
    std::sync::Arc::make_mut(&mut app.model.annotations)
        .annotations
        .push(crate::plumbing::persistence::Annotation {
            id: 1,
            page: 2,
            kind: "highlight".into(),
            text: "User live highlight".into(),
            color: "aqua".into(),
            created: "2026-12-21T11:00:00Z".into(),
            position: "rect:2;0.2,0.2,0.4,0.05".into(),
            style: "highlight".into(),
            note: String::new(),
            pdf_binding: None,
            quads: Vec::new(),
        });

    // Now duplicate sidecar read completes -> merges into latest in-memory annotations and queues save via PersistenceQueue.
    let dups = crate::plumbing::persistence::read_duplicate_annotations(
        std::slice::from_ref(&old_key),
        &resolver,
        &data_resolver,
        Some(&ann_root),
    )
    .unwrap();
    let _ = app.update(Msg::DuplicateSidecarsLoaded {
        target_path: new_pdf.clone(),
        result: Ok(dups.clone()),
    });

    // Verify BOTH the old highlight AND the user's live highlight are in memory.
    let texts: std::collections::HashSet<&str> = app
        .model
        .annotations
        .annotations
        .iter()
        .map(|a| a.text.as_str())
        .collect();
    assert!(texts.contains("Old highlight"));
    assert!(texts.contains("User live highlight"));

    // Simulate a write error during the merged annotation save!
    let (ann_dest, ann_gen) = match &app.pending_dedup.as_ref().unwrap().stage {
        crate::app::app_state::DedupStage::SavingMergedAnnotations {
            destination,
            generation,
            ..
        } => (destination.clone(), *generation),
        other => panic!("expected SavingMergedAnnotations, got {other:?}"),
    };
    let _ = app.update(Msg::PersistenceFinished {
        destination: ann_dest.clone(),
        generation: ann_gen,
        outcome: crate::plumbing::persistence::PersistenceOutcome::Error("disk full".into()),
    });
    // On write error, BOTH library entries and the old sidecar MUST remain untouched!
    assert!(app.pending_dedup.is_none());
    assert!(app.model.app_state.files.contains_key(&old_key));
    assert!(old_sidecar.exists(), "old sidecar must survive write failure");

    // Now retry the ordered sequence to completion (succeeding annotation save -> library save -> sidecar cleanup).
    app.pending_dedup = Some(crate::app::app_state::PendingDedup {
        target_path: new_pdf.clone(),
        target_key: new_key.clone(),
        duplicate_keys: vec![old_key.clone()],
        stage: crate::app::app_state::DedupStage::ReadingDuplicates { loaded: None },
    });
    let _ = app.update(Msg::DuplicateSidecarsLoaded {
        target_path: new_pdf.clone(),
        result: Ok(dups),
    });
    // Repeating the merge must not duplicate highlights!
    assert_eq!(app.model.annotations.annotations.len(), 2);

    let (ann_dest, ann_gen) = match &app.pending_dedup.as_ref().unwrap().stage {
        crate::app::app_state::DedupStage::SavingMergedAnnotations {
            destination,
            generation,
            ..
        } => (destination.clone(), *generation),
        other => panic!("expected SavingMergedAnnotations, got {other:?}"),
    };
    let _ = app.update(Msg::PersistenceFinished {
        destination: ann_dest,
        generation: ann_gen,
        outcome: crate::plumbing::persistence::PersistenceOutcome::Saved,
    });
    // Step 2 succeeded: old duplicate removed from app_state, now waiting on library save.
    assert!(!app.model.app_state.files.contains_key(&old_key));
    assert!(app.model.app_state.files.contains_key(&new_key));
    assert!(old_sidecar.exists(), "old sidecar must not be deleted before library.json saves");

    let lib_gen = match &app.pending_dedup.as_ref().unwrap().stage {
        crate::app::app_state::DedupStage::SavingDeduplicatedLibrary {
            generation, ..
        } => *generation,
        other => panic!("expected SavingDeduplicatedLibrary, got {other:?}"),
    };
    let cleanup_task = app.update(Msg::PersistenceFinished {
        destination: crate::plumbing::persistence::LIBRARY_STATE_DESTINATION.into(),
        generation: lib_gen,
        outcome: crate::plumbing::persistence::PersistenceOutcome::Saved,
    });
    assert!(app.pending_dedup.is_none());
    let _ = drain_task(cleanup_task);
    assert!(!old_sidecar.exists(), "old sidecar deleted only after library.json saved");
}
