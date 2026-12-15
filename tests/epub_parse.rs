//! Tests for EPUB parsing: spine order, TOC extraction, metadata, chapter rendering.

use enzim_reader::epub_support;

const QUIET_COAST: &str = "tests/fixtures/quiet-coast.epub";

#[test]
fn real_epub_loads_metadata_toc_and_ordered_chapters() {
    let result = epub_support::load_epub(QUIET_COAST).expect("load original EPUB fixture");

    assert!(
        !result.metadata.title.is_empty(),
        "Title should be non-empty"
    );

    assert!(!result.chapters.is_empty(), "Should have chapters");

    for (expected, ch) in result.chapters.iter().enumerate() {
        assert_eq!(ch.index, expected, "Chapter index mismatch");
    }

    assert!(!result.metadata.author.is_empty());
    assert!(!result.metadata.language.is_empty());
    assert!(
        result
            .chapters
            .iter()
            .any(|chapter| chapter.plain_text.len() > 50)
    );
    assert_eq!(
        result
            .toc
            .iter()
            .map(|entry| entry.chapter_index)
            .collect::<Vec<_>>(),
        (0..result.chapters.len()).collect::<Vec<_>>()
    );
    assert!(!result.toc.is_empty());
    for entry in &result.toc {
        assert!(!entry.title.is_empty());
        assert!(entry.chapter_index < result.chapters.len());
    }
}

#[test]
fn epub_links_keep_their_own_ranges_and_resolve_spine_destinations() {
    use enzim_reader::document_link::DocumentLink;

    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/reading-links.epub"
    );
    let book = enzim_reader::epub_support::load_epub(path).unwrap();
    let links = &book.chapter_links[0];
    assert_eq!(links.len(), 2);
    let label = |index: usize| {
        let range = links[index].range.clone();
        book.chapters[0]
            .plain_text
            .chars()
            .skip(range.start)
            .take(range.len())
            .collect::<String>()
    };
    assert_eq!(label(0), "INDEPENDENT_EXTERNAL_LINK");
    assert_eq!(label(1), "INDEPENDENT_CHAPTER_LINK");
    assert!(matches!(
        &links[0].target,
        DocumentLink::External(uri) if uri.as_str() == "https://example.invalid/v-r39-epub"
    ));
    assert_eq!(
        links[1].target,
        DocumentLink::EpubAnchor {
            chapter: 1,
            offset: 0
        }
    );
}
