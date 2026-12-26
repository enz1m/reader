//! Native document titlebar with measured actions and reading position.

use super::toolbar::toolbar_actions;
use super::*;

pub(crate) fn titlebar<'a>(
    model: &'a Model,
    theme: &'a EnzTheme,
    spacing: &SpacingScale,
    window_width: f32,
) -> Element<'a, Msg> {
    let is_reading = model.screen == Screen::Reading;
    let mut bar = enz_title_bar()
        .id("reader-app-window")
        .actions(
            toolbar_actions(model, theme, spacing),
            Msg::ToggleToolbarOverflow,
        )
        .action_dismiss(Msg::CloseToolbarOverflow)
        .action_menu_id_prefix("reader.toolbar.menu")
        .action_overflow_trigger_id(super::super::widgets::toolbar_overflow_trigger_id())
        .overflow_open(model.toolbar_overflow_open);

    if model.screen != Screen::Library {
        bar = bar.leading(super::super::widgets::icon_button_with_id(
            "book-open",
            Msg::GoLibrary,
            "Browse library",
            None,
            Some(iced::widget::Id::new("reader.library")),
        ));
    } else {
        bar = bar.title(crate::actions::translated_label("Library"));
    }

    // a phone's library is the app's main screen: its large title, as the other apps'
    if model.screen == Screen::Library && enzui_iced_widgets::phone::is_phone() {
        bar = bar.title("Library").phone_large_title(true);
    }

    if is_reading {
        let name = super::super::states::document_name(model);
        if enzui_iced_widgets::phone::is_phone() {
            // Give the document name the full fluid slot beside the two trailing icons
            // instead of the narrow default title share.
            bar = bar
                .push(
                    enz_text(name)
                        .size(TextSize::Headline)
                        .weight(iced::font::Weight::Semibold)
                        .single_line_elided()
                        .full_width(),
                )
                .fluid_content(120.0);
        } else {
            bar = bar.title(name);
        }
        if window_width >= 520.0 {
            bar = bar.center(
                enz_text(indicator_text(model))
                    .size(TextSize::Caption)
                    .tone(TextTone::Muted),
            );
        }
    }

    bar.into_element()
}
