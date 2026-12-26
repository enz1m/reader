//! Writing pages of the open PDF to a file or folder the person chooses.

use super::*;

use crate::picker::PickerTarget;
use crate::plumbing::pdf_ops::{self, ExtractPublicationDebt, PdfWriteError};
use crate::user_copy::PdfWriteOperation;
use iced::Task;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// Pages waiting for their destination, or being written to it.
#[derive(Clone, Debug)]
pub(crate) struct PageExport {
    source: PathBuf,
    pages: ExportPages,
    pub(crate) writing: bool,
}

#[derive(Clone, Debug)]
enum ExportPages {
    /// These pages (0-based) into one PDF.
    Together(Vec<usize>),
    /// Every page into a PDF of its own.
    Each,
}

/// What a finished export wrote, or its failure with the custody of its outputs.
#[derive(Clone, Debug)]
pub struct PageExportResult {
    written: Result<Vec<PathBuf>, PdfWriteError>,
    debt: Arc<Mutex<ExtractPublicationDebt>>,
}

impl PageExport {
    fn operation(&self) -> PdfWriteOperation {
        match self.pages {
            ExportPages::Together(_) => PdfWriteOperation::Extract,
            ExportPages::Each => PdfWriteOperation::Split,
        }
    }

    /// Writes the pages. Blocks for as long as the drive takes.
    pub(crate) fn write(&self, destination: &Path) -> PageExportResult {
        let mut debt = ExtractPublicationDebt::default();
        let written = match &self.pages {
            ExportPages::Together(indices) => {
                pdf_ops::extract_pages(&self.source, indices, destination)
                    .map(|()| vec![destination.to_path_buf()])
            }
            ExportPages::Each => {
                pdf_ops::split_pdf_with_custody(&self.source, destination, &mut debt)
            }
        };
        PageExportResult {
            written,
            debt: Arc::new(Mutex::new(debt)),
        }
    }
}

impl App {
    // Merged pages have no source page in the open document; refuse rather than extracting a
    // different page.
    pub(crate) fn extract_pages(&mut self, ids: &[u64]) -> Task<Msg> {
        let mut indices = Vec::with_capacity(ids.len());
        for id in ids {
            let position = self.model.arrangement.position(*id);
            match position
                .and_then(|index| self.model.arrangement.get(index))
                .map(|entry| &entry.source)
            {
                Some(crate::pages::PageSource::Original(index)) => indices.push(*index),
                Some(_) => {
                    self.model
                        .refuse("Only pages from this document can be extracted yet.");
                    return Task::none();
                }
                None => {}
            }
        }
        if indices.is_empty() {
            return Task::none();
        }
        self.choose_export_destination(ExportPages::Together(indices), PickerTarget::ExtractPages)
    }

    pub(crate) fn split_pdf(&mut self) -> Task<Msg> {
        self.choose_export_destination(ExportPages::Each, PickerTarget::SplitFolder)
    }

    fn choose_export_destination(&mut self, pages: ExportPages, target: PickerTarget) -> Task<Msg> {
        let Some(source) = self.model.file_path.clone() else {
            return Task::none();
        };
        if self
            .page_export
            .as_ref()
            .is_some_and(|export| export.writing)
        {
            self.model.refuse("Other pages are still being written.");
            return Task::none();
        }
        if self.picker.is_pending() {
            return Task::none();
        }
        if let ExportPages::Together(indices) = &pages {
            self.picker
                .suggest_save_as(pdf_ops::extract_destination(&source, indices));
        }
        self.page_export = Some(PageExport {
            source,
            pages,
            writing: false,
        });
        if let Some(window) = self.main_window {
            return self.begin_parented_pick(target, window);
        }
        self.open_pick_unparented(target)
    }

    pub(crate) fn write_chosen_pages(&mut self, destination: PathBuf) -> Task<Msg> {
        let Some(export) = self.page_export.as_mut() else {
            return Task::none();
        };
        export.writing = true;
        let export = export.clone();
        self.model.announce("Writing pages…");
        self.dispatch_blocking(move || export.write(&destination))
            .map(|result| {
                Msg::PagesExported(result.unwrap_or_else(|error| PageExportResult {
                    written: Err(format!("page export worker failed: {error}").into()),
                    debt: Arc::default(),
                }))
            })
    }

    pub(crate) fn pages_exported(&mut self, result: PageExportResult) -> Task<Msg> {
        let Some(export) = self.page_export.take() else {
            return Task::none();
        };
        match result.written {
            Ok(written) => self.model.announce(match (&export.pages, &written[..]) {
                (ExportPages::Together(indices), [file]) if indices.len() == 1 => {
                    format!("Extracted page to {}", crate::user_copy::path_name(file))
                }
                (ExportPages::Together(indices), [file]) => format!(
                    "Extracted {} pages to {}",
                    indices.len(),
                    crate::user_copy::path_name(file)
                ),
                (_, files) => format!("Split into {} files", files.len()),
            }),
            Err(error) => {
                let debt = result
                    .debt
                    .lock()
                    .map(|mut debt| std::mem::take(&mut *debt))
                    .unwrap_or_default();
                if !debt.completed.is_empty() || debt.uncertain.is_some() {
                    crate::user_copy::PdfWriteFailure::new(export.operation(), error)
                        .log_diagnostic();
                    self.install_extract_publication_debt(debt);
                } else {
                    self.report_pdf_write_failure(export.operation(), error);
                }
            }
        }
        Task::none()
    }
}
