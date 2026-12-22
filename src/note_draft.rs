//! Keeps a typed note until it is saved or the user discards it.

use enzui_iced_widgets::modal_host::{ModalFocusLifecycle, ModalHostEvent};
use enzui_iced_widgets::save_changes_dialog::{
    EnzSaveChangesDialog, SaveChangesAction, SaveChangesEvent, enz_save_changes_dialog,
    save_changes_action_id,
};
use iced::{Task, window};

use crate::actions::translated_label;
use crate::app::{AdmissionResult, App, PdfMutationIntent};
use crate::message::Msg;
use crate::model::{Model, Overlay};
use crate::view::note_editor::{can_save, committed_note};

const DIALOG: &str = "reader-unsaved-note";

/// The window close that a question or a save holds back.
type Close = Option<Option<window::Id>>;

#[derive(Default)]
pub(crate) struct NoteDraft {
    original: String,
    asking: Option<(Close, ModalFocusLifecycle)>,
    saving: Option<NoteSave>,
}

struct NoteSave {
    native_id: String,
    landed: bool,
    close: Close,
}

impl NoteDraft {
    pub(crate) fn opened(model: &Model) -> Self {
        Self {
            original: committed_note(model).unwrap_or_default(),
            ..Self::default()
        }
    }

    pub(crate) fn asking(&self) -> Option<&ModalFocusLifecycle> {
        self.asking.as_ref().map(|(_, focus)| focus)
    }

    pub(crate) fn is_saving(&self) -> bool {
        self.saving.is_some()
    }
}

pub(crate) fn dialog<'a>() -> EnzSaveChangesDialog<'a, Msg> {
    enz_save_changes_dialog(
        translated_label("Save this note?"),
        translated_label("If you don’t save it, what you typed is lost."),
        Msg::UnsavedNote,
    )
    .id_prefix(DIALOG)
}

impl App {
    /// Handles a message that would drop the open note while it is changed or being saved.
    pub(crate) fn guard_note_draft(&mut self, message: &Msg) -> Option<Task<Msg>> {
        let close = match message {
            Msg::CloseWindow(window) => Some(*window),
            Msg::CloseOverlay => None,
            Msg::ShellDialogEvent(event) if event.dismissal().is_some() => None,
            _ => return None,
        };
        if self.model.overlay != Some(Overlay::NoteEditor) {
            return None;
        }
        if let Some(save) = self.model.note_draft.saving.as_mut() {
            save.close = close.or(save.close);
            return Some(Task::none());
        }
        if committed_note(&self.model).is_none_or(|text| text == self.model.note_draft.original) {
            return None;
        }
        let action = if can_save(&self.model) {
            SaveChangesAction::SaveAll
        } else {
            SaveChangesAction::Cancel
        };
        let (lifecycle, focus) =
            ModalFocusLifecycle::open_at(DIALOG, None, save_changes_action_id(DIALOG, action));
        self.model.note_draft.asking = Some((close, lifecycle));
        Some(iced::advanced::widget::operate(focus))
    }

    pub(crate) fn answer_unsaved_note(&mut self, event: SaveChangesEvent) -> Task<Msg> {
        let Some((close, lifecycle)) = self.model.note_draft.asking.take() else {
            return Task::none();
        };
        let step = match event {
            SaveChangesEvent::Action(action) => {
                let task = match action {
                    SaveChangesAction::Cancel => return Task::none(),
                    SaveChangesAction::Discard => self.batch5_close_overlay(),
                    SaveChangesAction::SaveAll => self.batch7_commit_note_editor(),
                };
                if let Some(save) = self.model.note_draft.saving.as_mut() {
                    save.close = close;
                } else if self.model.overlay.is_none()
                    && let Some(window) = close
                {
                    return Task::batch([task, self.begin_close_drain(window)]);
                }
                return task;
            }
            SaveChangesEvent::FocusNext => ModalHostEvent::FocusNext,
            SaveChangesEvent::FocusPrevious => ModalHostEvent::FocusPrevious,
        };
        let task = lifecycle.reduce(step).into_task();
        self.model.note_draft.asking = Some((close, lifecycle));
        task
    }

    /// Holds the composer open until the write it asked for lands or fails.
    pub(crate) fn begin_note_save(&mut self, result: &AdmissionResult) {
        let intent = match result {
            AdmissionResult::Admitted => self.pdf_mutation_active.as_ref().map(|op| &op.intent),
            AdmissionResult::Queued => self.pdf_mutation_pending.as_ref().map(|op| &op.intent),
            AdmissionResult::Refused => None,
        };
        self.model.note_draft.saving = intent.map(|intent| NoteSave {
            native_id: intent.native_id(),
            landed: false,
            close: None,
        });
    }

    pub(crate) fn note_save_landed(&mut self, intent: &PdfMutationIntent) {
        if let Some(save) = self.model.note_draft.saving.as_mut()
            && matches!(
                intent,
                PdfMutationIntent::Create(_) | PdfMutationIntent::EditContents(_)
            )
            && intent.native_id() == save.native_id
        {
            save.landed = true;
        }
    }

    pub(crate) fn settle_note_save(&mut self) -> Task<Msg> {
        let Some(save) = self.model.note_draft.saving.as_ref() else {
            return Task::none();
        };
        if save.landed {
            let close = save.close;
            let dismissed = self.batch5_close_overlay();
            return match close {
                Some(window) => Task::batch([dismissed, self.begin_close_drain(window)]),
                None => dismissed,
            };
        }
        let ours = |intent: &PdfMutationIntent| intent.native_id() == save.native_id;
        // An unresolved write blocks the queue, so take the note back instead of waiting.
        if self.pdf_mutation_uncertain.is_some() {
            self.pdf_mutation_pending
                .take_if(|pending| ours(&pending.intent));
        }
        let waiting = self
            .pdf_mutation_active
            .as_ref()
            .is_some_and(|op| ours(&op.intent))
            || [&self.pdf_mutation_busy_retry, &self.pdf_mutation_pending]
                .into_iter()
                .flatten()
                .any(|op| ours(&op.intent));
        if !waiting {
            self.model.note_draft.saving = None;
        }
        Task::none()
    }
}
