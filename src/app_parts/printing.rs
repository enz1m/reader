use iced::Task;

use super::*;

impl Model {
    pub(crate) fn can_print(&self) -> bool {
        self.screen == Screen::Reading
            && self.format == Format::Pdf
            && self.file_path.is_some()
            && self.page_count > 0
            && !self.loading
            && self.error.is_none()
    }
}

impl App {
    pub(crate) fn print_document(&mut self) -> Task<Msg> {
        if self.print_job.is_some()
            || self.picker.is_pending()
            || self.pending_pick.is_some()
            || !self.model.can_print()
            || self.model.overlay.is_some()
            || self.model.pending_page_action.is_some()
            || self.model.signing.is_some()
            || !matches!(self.close_state, CloseState::Idle)
        {
            return Task::none();
        }
        let path = self.model.file_path.clone().expect("printable PDF path");
        let password = self.model.pdf_password.clone();
        let title = path
            .file_name()
            .unwrap_or(path.as_os_str())
            .to_string_lossy()
            .into_owned();
        let page_count = self.model.page_count;
        let current_page = self.model.current_page;
        let dispatcher = self.blocking_dispatcher.clone();
        let prepare_generation = self.next_blocking_generation();
        let render_generation = self.next_blocking_generation();
        let parent = self
            .main_window
            .map_or_else(|| Task::done(None), iced::window::wayland_parent_export);
        let task = parent.then(move |payload| {
            let path = path.clone();
            let password = password.clone();
            let title = title.clone();
            let dispatcher = dispatcher.clone();
            let prepare = dispatcher.submit(prepare_generation, move |_| {
                let file = std::fs::File::open(path)?;
                let owned = enzui_iced_wayland::owned_window_from_payload(payload);
                let export = owned.and_then(|window| {
                    enzui_iced_wayland::ParentExport::open(
                        &window,
                        window.generation(),
                        &enzui_iced_core::portal::cancel::PortalCancel::new(),
                        std::time::Duration::from_secs(5),
                    )
                    .ok()
                });
                Ok::<_, std::io::Error>((
                    crate::print::Source {
                        file,
                        password,
                        title,
                        page_count,
                        current_page,
                    },
                    export,
                ))
            });
            Task::future(async move {
                let result = async {
                    let (source, export) = prepare.await.into_result()??;
                    let parent = export.as_ref().map(|export| export.parent_handle());
                    crate::print::print(
                        source,
                        parent.as_ref().map_or("", |handle| handle.as_str()),
                        &dispatcher,
                        render_generation,
                    )
                    .await
                }
                .await;
                if let Err(error) = &result {
                    eprintln!("reader: print: {error}");
                }
                Msg::PrintFinished {
                    generation: prepare_generation,
                    failed: result.is_err(),
                }
            })
        });
        let (task, handle) = task.abortable();
        self.print_job = Some((prepare_generation, handle.abort_on_drop()));
        task
    }

    pub(crate) fn finish_print(&mut self, generation: u64, failed: bool) -> Task<Msg> {
        if self.print_job.as_ref().map(|(active, _)| *active) != Some(generation) {
            return Task::none();
        }
        self.print_job = None;
        if failed {
            self.model
                .refuse(crate::actions::translated_label("Couldn’t print the PDF."));
        }
        Task::none()
    }
}
