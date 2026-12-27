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

    // (reading on a phone it is in the menu: the name needs the room)
    let phone = enzui_iced_widgets::phone::is_phone();
    if model.screen != Screen::Library && !(is_reading && phone) {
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

    if is_reading {
        let name = super::super::states::document_name(model);
        if phone {
            // a name too long for the bar: a tap on it shows all of it
            bar = bar
                .file_name_title(true)
                .fluid_content(0.0)
                .on_title_press(Msg::ShowDocumentName);
        }
        bar = bar.title(name);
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
