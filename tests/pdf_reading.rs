use enzim_reader::pdf;

#[test]
fn pdf_link_actions_reject_file_and_script_uris() {
    use enzim_reader::document_link::DocumentLink;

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
