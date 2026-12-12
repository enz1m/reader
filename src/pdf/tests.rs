use super::*;

#[test]
fn argb32_multi_row_uses_stride_per_row() {
    let data = vec![
        0, 0, 255, 255, 9, 9, 9, 9, // row 0 + padding
        255, 0, 0, 255, 7, 7, 7, 7, // row 1 + padding
    ];
    let out = argb32_to_rgba(&data, 8, 1, 2);
    assert_eq!(
        out,
        vec![
            255, 0, 0, 255, /* row0 red */ 0, 0, 255, 255 /* row1 blue */
        ],
        "each row reordered BGRA→RGBA, padding dropped"
    );
}

#[test]
fn scroll_band_matches_full_render_after_reopening_the_document() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("band.pdf");
    let path_str = path.to_str().unwrap();
    crate::perf_tests::build_pdf(&path, 4, None);

    let check = |pages: usize, password: Option<&str>, indices: &[usize]| {
        let full = render_pages(path_str, password, indices).unwrap();
        let (band, text) = render_page_band(path_str, password, indices).unwrap();
        assert_eq!(full.extents.len(), pages);
        assert_eq!(full.total_pages, pages);
        assert_eq!(text, full.text);
        assert_eq!(band.len(), full.pages.len());
        for (page, expected) in band.iter().zip(full.pages) {
            assert_eq!(
                (page.index, page.width, page.height),
                (expected.index, expected.width, expected.height)
            );
            assert!(
                page.rgba == expected.rgba,
                "pixels differ on page {}",
                page.index
            );
        }
    };
    check(4, None, &[3, 0, usize::MAX, 3]);
    crate::perf_tests::build_pdf(&path, 2, Some("reader-test-key"));
    assert_eq!(
        render_page_band(path_str, None, &[0]).unwrap_err(),
        render_pages(path_str, None, &[0]).err().unwrap()
    );
    check(2, Some("reader-test-key"), &[3, 1, 0]);
}
