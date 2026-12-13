use super::*;
use crate::model::EpubViewMode;

const W: f32 = 1400.0;
const H: f32 = 900.0;
fn continuous() -> App {
    let mut app = app_reading_epub();
    let _ = app.update(Msg::GoToChapter(5));
    let _ = app.update(Msg::WindowResized(iced::Size::new(W, H)));
    app
}

fn paginated() -> App {
    let mut app = continuous();
    let _ = app.update(Msg::ToggleEpubViewMode);
    assert_eq!(app.model().epub_view_mode, EpubViewMode::Paginated);
    assert!(
        app.model().epub_page_count() > 1,
        "the fixture chapter must span several pages for these gates to \
         mean anything, got {}",
        app.model().epub_page_count()
    );
    app
}

fn painted_text(app: &App) -> String {
    app.model()
        .epub_page_content
        .iter()
        .map(|p| p.text.as_str())
        .collect::<Vec<_>>()
        .join("\n")
}

fn effect_count(task: iced::Task<Msg>) -> usize {
    match iced_test::runtime::task::into_stream(task) {
        Some(stream) => iced_test::futures::futures::executor::block_on(async move {
            use iced_test::futures::futures::StreamExt;
            stream.count().await
        }),
        None => 0,
    }
}
