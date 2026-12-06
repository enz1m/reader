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

#[test]
fn selection_uses_glyph_coordinates_across_scripts() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/selection-scripts.pdf"
    );
    let rendered = pdf::render_pdf(path, None).unwrap();
    let glyphs = &rendered.text[0].glyphs;
    for (left, right, y, expected) in [
        (39., 400., 108., "INDEPENDENT Latin selection sample"),
        (39., 400., 148., "INDEPENDENT 日本語 中文 한국어"),
        (179., 267., 198., "שלום עולם"),
        (272., 430., 198., "مرحبا بالعالم العربية"),
    ] {
        let range = glyphs.caret_at(left, y)..glyphs.caret_at(right, y);
        assert_eq!(pdf::PdfPageText::selected_text(glyphs, range), expected);
    }
}
