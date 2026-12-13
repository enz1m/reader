use reader_app::{pdf, search::PdfSearchIndex};

#[test]
fn pdf_links_expose_only_document_destinations_and_allowed_uris() {
    use reader_app::document_link::DocumentLink;

    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/reading-links.pdf"
    );
    let rendered = pdf::render_pdf(path, None).unwrap();
    let links = &rendered.text[0].links;
    assert_eq!(links.len(), 2);
    assert!(
        links
            .iter()
            .any(|link| link.target == DocumentLink::PdfPage(1))
    );
    assert!(links.iter().any(|link| matches!(
        &link.target,
        DocumentLink::External(uri) if uri.as_str() == "https://example.invalid/v-r39-link"
    )));

    let scan = pdf::searchable_page_text(path, None).unwrap();
    let mut page = pdf::PdfPageText::default();
    page.absorb(rendered.text.into_iter().next().unwrap());
    page.absorb_search_text(scan.pages.into_iter().next().unwrap());
    assert_eq!(page.links.len(), 2);
}

#[test]
fn pdf_link_actions_reject_file_and_script_uris() {
    use reader_app::document_link::DocumentLink;

    let fixture = include_bytes!("fixtures/reading-links.pdf");
    let allowed = b"https://example.invalid/v-r39-link";
    let offset = fixture
        .windows(allowed.len())
        .position(|uri| uri == allowed)
        .unwrap();
    for disallowed in [b"file:///tmp/fixture".as_slice(), b"javascript:alert"] {
        let mut bytes = fixture.to_vec();
        let uri = &mut bytes[offset..offset + allowed.len()];
        uri.fill(b'x');
        uri[..disallowed.len()].copy_from_slice(disallowed);
        let temp = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(temp.path(), bytes).unwrap();
        let rendered = pdf::render_pdf(temp.path().to_str().unwrap(), None).unwrap();
        assert_eq!(rendered.text[0].links.len(), 1);
        assert_eq!(rendered.text[0].links[0].target, DocumentLink::PdfPage(1));
    }
}
