use super::*;
use crate::message::Msg;
use crate::model::{Format, PendingPageAction, Screen};
use crate::plumbing::pdf_ops;
use enzui_iced_core::modal::DismissCause;
use enzui_iced_widgets::confirm_dialog::ConfirmDialogEvent;

fn tmpdir(label: &str) -> std::path::PathBuf {
    let base = std::env::temp_dir().join(format!(
        "reader-arr-{}-{}-{:?}",
        label,
        std::process::id(),
        std::thread::current().id()
    ));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).unwrap();
    base
}

fn fixture() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/test-multipage.pdf")
}

fn app_in_arranger(dir: &std::path::Path) -> (App, std::path::PathBuf) {
    let pdf = dir.join("doc.pdf");
    std::fs::copy(fixture(), &pdf).unwrap();
    let (mut app, _t) = App::test_new();
    app.model.file_path = Some(pdf.clone());
    app.model.file_name = "doc.pdf".to_string();
    app.model.format = Format::Pdf;
    app.model.screen = Screen::Reading;
    app.model.page_count = 5;
    app.model.total_page_count = 5;
    app.load_annotations_for_document(&pdf);
    let _ = app.update(Msg::OpenPageArranger);
    (app, pdf)
}

fn labels(app: &App) -> Vec<String> {
    app.model
        .arrangement
        .entries()
        .iter()
        .map(|e| e.label.clone())
        .collect()
}

fn ids(app: &App) -> Vec<u64> {
    app.model
        .arrangement
        .entries()
        .iter()
        .map(|e| e.id)
        .collect()
}

fn confirm(app: &mut App) {
    let _ = app.update(Msg::PageConfirmEvent(ConfirmDialogEvent::Resolved(
        DismissCause::DefaultAction,
    )));
}

#[test]
fn bulk_delete_requires_confirmation_and_extract_preserves_the_source() {
    {
        let dir = tmpdir("grid-delete");
        let (mut app, _p) = app_in_arranger(&dir);
        let all = ids(&app);
        let _ = app.update(Msg::RequestDeletePages(vec![all[1], all[3]]));
        assert_eq!(
            app.model.pending_page_action,
            Some(PendingPageAction::DeletePages(vec![all[1], all[3]])),
            "it asks first"
        );
        confirm(&mut app);
        assert_eq!(labels(&app), vec!["Page 1", "Page 3", "Page 5"]);

        let _ = app.update(Msg::RequestDeletePages(ids(&app)));
        assert_eq!(app.model.pending_page_action, None, "every page: refused");
        assert_eq!(labels(&app).len(), 3);
        let _ = std::fs::remove_dir_all(&dir);
    }
    {
        let dir = tmpdir("grid-extract");
        let (mut app, pdf) = app_in_arranger(&dir);
        let all = ids(&app);
        let backend = crate::picker::tests::ScriptedBackend::silent();
        let log = backend.log();
        app.picker = crate::picker::Picker::with_backend(Box::new(backend));
        let _ = app.update(Msg::RequestExtractPages(vec![all[4], all[1]]));
        assert_eq!(
            log.lock().unwrap().names,
            [Some("doc-pages-2-5.pdf".to_string())],
            "it asks where the pages go"
        );
        let out = dir.join("chosen.pdf");
        std::fs::write(&out, b"replaced after the chooser asked").unwrap();
        let result = app.page_export.as_ref().unwrap().write(&out);
        let _ = app.update(Msg::PagesExported(result));
        assert!(app.page_export.is_none());
        assert!(out.exists(), "wrote {out:?}");
        assert_eq!(pdf_ops::page_count(&out).unwrap(), 2);
        assert_eq!(
            pdf_ops::page_count(&pdf).unwrap(),
            5,
            "the source is unchanged"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
