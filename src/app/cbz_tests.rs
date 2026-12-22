use super::*;
use std::io::{Cursor, Write};

fn png(value: u8) -> Vec<u8> {
    let pixels = image::RgbaImage::from_pixel(
        3,
        4,
        image::Rgba([value, value.wrapping_add(1), value.wrapping_add(2), 255]),
    );
    let mut bytes = Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(pixels)
        .write_to(&mut bytes, image::ImageFormat::Png)
        .unwrap();
    bytes.into_inner()
}

fn cbz(entries: &[(&str, Vec<u8>)]) -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("comic.cbz");
    let mut archive = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
    let options = zip::write::SimpleFileOptions::default();
    for (name, bytes) in entries {
        archive.start_file(*name, options).unwrap();
        archive.write_all(bytes).unwrap();
    }
    archive.finish().unwrap();
    (dir, path)
}

fn settle(app: &mut App, task: Task<Msg>) {
    for message in drain_task(task) {
        drop(app.update(message));
    }
}

#[test]
fn a_comic_with_a_damaged_page_opens_and_keeps_its_place() {
    let damaged = || b"not an image".to_vec();
    let (_dir, path) = cbz(&[
        ("page1.png", damaged()),
        ("page2.png", png(2)),
        ("page3.png", damaged()),
        ("page4.png", png(4)),
    ]);
    let (mut app, _task) = App::test_new();
    let task = app.open(path);
    settle(&mut app, task);
    assert_eq!(app.model.screen, Screen::Reading);
    assert_eq!(app.model.page_count, 4);
    for page in 1..4 {
        let task = app.update(Msg::GoToPage(page));
        settle(&mut app, task);
    }
    assert!(app.model.pages.contains(1) && app.model.pages.contains(3));
    assert!(app.model.raster_failed.contains(&2));

    let (_dir, path) = cbz(&[("page1.png", damaged())]);
    let task = app.open(path);
    settle(&mut app, task);
    assert_eq!(app.model.screen, Screen::Library);
}
