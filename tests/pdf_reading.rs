use reader_app::{pdf, search::PdfSearchIndex};

#[test]
fn search_indexes_the_end_of_a_dense_page() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/dense-search.pdf"
    );
    let scan = pdf::searchable_page_text(path, None).unwrap();
    assert!(!scan.truncated);
    let search = PdfSearchIndex::build(scan.pages);
    for needle in [
        "Row 080",
        "Row 081",
        "Row 090",
        "LAST_LINE_NEEDLE_INDEPENDENT",
    ] {
        let hits = search.run(needle);
        assert_eq!(hits.len(), 1, "{needle}");
        assert_eq!(hits[0].page, 0);
        let [left, bottom, right, top] = hits[0].rect;
        assert!(left < right && bottom < top, "{needle}");
    }
}
