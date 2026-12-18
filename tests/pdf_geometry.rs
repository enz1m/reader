use enzim_reader::pdf;
use lopdf::{Document, Object, Stream, dictionary};

#[test]
fn extreme_page_sizes_preserve_ink_and_aspect_ratio_with_bounded_memory() {
    for (width, height) in [
        (72.0, 7_200.0),
        (7_200.0, 72.0),
        (7.2, 7.2),
        (14_400.0, 14_400.0),
    ] {
        check_geometry(width, height);
    }
}

fn check_geometry(width: f32, height: f32) {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("geometry.pdf");
    let mut doc = Document::with_version("1.7");
    let pages = doc.new_object_id();
    let ink = format!("0 0 0 rg 0 0 {} {} re f", width / 2.0, height / 2.0);
    let contents = doc.add_object(Stream::new(dictionary! {}, ink.into_bytes()));
    let page = doc.add_object(dictionary! {
        "Type" => "Page", "Parent" => pages, "Contents" => contents,
        "MediaBox" => vec![0.into(), 0.into(), Object::Real(width), Object::Real(height)],
    });
    doc.objects.insert(
        pages,
        dictionary! {
            "Type" => "Pages", "Kids" => vec![Object::Reference(page)], "Count" => 1,
        }
        .into(),
    );
    let root = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages });
    doc.trailer.set("Root", root);
    doc.save(&path).unwrap();

    let path = path.to_str().unwrap();
    let render =
        pdf::render_pdf(path, None).unwrap_or_else(|error| panic!("{width} × {height}: {error}"));
    let [page] = render.pages.as_slice() else {
        panic!("expected one rendered page");
    };
    let extent = pdf::page_extents(path, None).unwrap()[0];
    assert_eq!((extent.width, extent.height), (page.width, page.height));
    assert!(page.width.max(page.height) <= 8192);
    assert!(page.width.min(page.height) >= 64);
    assert!(page.rgba.len() <= 16 * 1024 * 1024);
    let ratio = f64::from(page.width) / f64::from(page.height);
    assert!(((ratio / f64::from(width / height)) - 1.0).abs() < 0.02);
    let ink = pixel(page, page.width / 4, 3 * page.height / 4);
    let paper = pixel(page, 3 * page.width / 4, page.height / 4);
    assert!(
        ink < 10 && paper > 245,
        "{width} × {height}: ink={ink}, paper={paper}"
    );
}

fn pixel(page: &enzim_reader::message::PageBitmap, x: u32, y: u32) -> u8 {
    page.rgba[(4 * (y * page.width + x)) as usize]
}
