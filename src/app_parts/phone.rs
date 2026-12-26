//! Phone-only reducer arms: the pinch zoom and the system Back.

use super::*;

use iced::Task;

impl App {
    /// Phone: a pinch zooms relative to the factor it began at (steps under 3 % are skipped:
    /// every change re-renders the visible pages); when the fingers lift, what was between them
    /// is scrolled back between them (rather than to the top of the page)
    pub(crate) fn batch6_pinch(
        &mut self,
        event: enzui_iced_widgets::pinch::PinchEvent,
    ) -> Task<Msg> {
        use enzui_iced_widgets::pinch::PinchEvent;
        if !self.model.page_view_controls_supported() {
            return Task::none();
        }
        match event {
            PinchEvent::Start => {
                self.leave_page_fit();
                self.pinch_base = Some(self.model.zoom.factor());
                self.pinch_anchor =
                    Some(((self.pages_scroll_x, self.model.pages_scroll_offset), None));
            }
            PinchEvent::Change { scale, center } => {
                if let Some((start, None)) = self.pinch_anchor {
                    let y = (center.y - crate::view::widgets::titlebar_height()).max(0.0);
                    self.pinch_anchor = Some((start, Some((center.x, y))));
                }
                if let Some(base) = self.pinch_base {
                    let now = self.model.zoom.factor();
                    let next = base * scale;
                    if (next - now).abs() > now * 0.03 {
                        self.model.zoom.set(next);
                    }
                }
            }
            PinchEvent::End => {
                let anchor = self.pinch_anchor.take();
                if let Some(base) = self.pinch_base.take() {
                    return match anchor {
                        Some(((sx, sy), Some((x, y)))) if base > 0.0 => {
                            // page sizes scale with the zoom, so the document point under the
                            // fingers moves by the same factor (sideways too, once wider than the view)
                            let k = self.model.zoom.factor() / base;
                            self.model.pages_scroll_offset = ((sy + y) * k - y).max(0.0);
                            let new_x = ((sx + x) * k - x).max(0.0);
                            self.pages_scroll_x = new_x;
                            iced::widget::operation::scroll_to(
                                crate::view::reading::pages_scroll_id(),
                                iced::widget::scrollable::AbsoluteOffset {
                                    x: new_x,
                                    y: self.model.pages_scroll_offset,
                                },
                                iced::advanced::widget::operation::Animation::Instant,
                            )
                        }
                        _ => self.realign_current_page(),
                    };
                }
            }
        }
        Task::none()
    }

    /// Phone Back: the top thing closes first (file chooser, menus, dialog, overlay, sidebar
    /// drawer), then a document goes back to the library; on the library nothing redraws and
    /// the compositor leaves the app
    pub(crate) fn phone_back(&mut self) -> Task<Msg> {
        if self.picker.fallback_is_open() {
            self.picker
                .cancel(enzui_iced_widgets::file_chooser::CancelReason::Application);
            return Task::none();
        }
        if self.model.context_menu.take().is_some() {
            return Task::none();
        }
        if self.model.toolbar_overflow_open {
            return self.update(Msg::CloseToolbarOverflow);
        }
        if self.model.reading_theme_menu_open {
            return self.update(Msg::CloseReadingThemeMenu);
        }
        // a footnote popup closes before anything under it
        if self.model.active_footnote.is_some() {
            return self.update(Msg::DismissFootnote);
        }
        if let Some(key) = self.model.dialogs.topmost().cloned() {
            return self
                .model
                .dialogs
                .dismiss(&key, enzui_iced_core::modal::DismissCause::Escape)
                .1;
        }
        if self.model.overlay.is_some() {
            return self.update(Msg::CloseOverlay);
        }
        // in the Annotations drawer, an inline note edit is cancelled and the annotation tools
        // fold before the drawer closes
        if self.model.nav.overlay_open
            && self.model.sidebar_tab == crate::model::SidebarTab::Annotations
        {
            if self.model.editing_annotation.is_some() {
                return self.update(Msg::CancelEditAnnotation);
            }
            if self.model.annotation_tools_expanded {
                return self.update(Msg::ToggleAnnotationTools(false));
            }
        }
        let before = self.model.nav;
        self.model.nav.dismiss_overlay();
        if self.model.nav != before {
            return Task::none();
        }
        // on the page: the page-number entry, then a selection's actions and the selection
        // itself are dropped before going back to the library
        if self.model.page_entry.is_some() {
            self.model.page_entry = None;
            return Task::none();
        }
        if self.model.pdf_selection_actions {
            return self.update(Msg::DismissPdfSelectionActions);
        }
        if self.model.pdf_selection.is_some() {
            return self.update(Msg::ClearPdfSelection);
        }
        if self.model.active_selection.is_some() {
            return self.update(Msg::DismissSelectionActions);
        }
        if self.model.screen == crate::model::Screen::Reading {
            return self.update(Msg::GoLibrary);
        }
        Task::none()
    }
}
