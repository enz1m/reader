//! Edits to a PDF its owner made read-only: refused, with a copy offered instead.

use super::*;

use iced::Task;
use std::path::{Path, PathBuf};

/// Whether `path` may not be written. An edit replaces the file, which needs only a
/// writable folder, so the write itself never notices the file's own permission.
pub(crate) fn is_read_only(path: &Path) -> bool {
    std::fs::metadata(path).is_ok_and(|metadata| {
        metadata.permissions().readonly()
            || rustix::fs::access(path, rustix::fs::Access::WRITE_OK).is_err()
    })
}

/// The contents alone, so the copy does not inherit the read-only permission.
fn write_copy(source: &Path, destination: &Path) -> Result<(), String> {
    let same = |a: &Path, b: &Path| matches!((a.canonicalize(), b.canonicalize()), (Ok(a), Ok(b)) if a == b);
    if same(source, destination) {
        return Err("Choose another name or folder for the copy.".to_string());
    }
    let write = || -> std::io::Result<()> {
        let folder = destination.parent().unwrap_or(Path::new("."));
        let mut staged = tempfile::Builder::new()
            .permissions(std::os::unix::fs::PermissionsExt::from_mode(0o666))
            .tempfile_in(folder)?;
        let mut opened = std::fs::File::open(source)?;
        // The kernel's SMB client fills what a file gained since its folder was
        // listed with zeros, unless its name is looked up after opening it.
        let _ = std::fs::symlink_metadata(source);
        std::io::copy(&mut opened, staged.as_file_mut())?;
        staged.as_file().sync_all()?;
        staged.persist(destination)?;
        Ok(())
    };
    write().map_err(|error| {
        match error.kind() {
            std::io::ErrorKind::StorageFull => "The drive is full.",
            std::io::ErrorKind::PermissionDenied | std::io::ErrorKind::ReadOnlyFilesystem => {
                "That folder is read-only."
            }
            _ => "Try another folder.",
        }
        .to_string()
    })
}

impl App {
    /// Refuse an edit of a read-only PDF and offer to save a copy.
    pub(crate) fn refuse_read_only_pdf(&mut self) -> bool {
        let read_only = self.model.file_path.as_deref().is_some_and(is_read_only);
        if read_only {
            self.model.read_only_notice = true;
        }
        read_only
    }

    pub(crate) fn choose_editable_copy(&mut self) -> Task<Msg> {
        let Some(source) = self.model.file_path.as_deref() else {
            return Task::none();
        };
        self.picker
            .suggest_save_as(crate::picker::beside_with_suffix(source, "_copy"));
        if let Some(window) = self.main_window {
            return self.begin_parented_pick(crate::picker::PickerTarget::SaveCopy, window);
        }
        self.open_pick_unparented(crate::picker::PickerTarget::SaveCopy)
    }

    pub(crate) fn write_editable_copy(&mut self, destination: PathBuf) -> Task<Msg> {
        let Some(source) = self.model.file_path.clone() else {
            return Task::none();
        };
        let from = source.clone();
        self.dispatch_blocking(move || write_copy(&from, &destination).map(|()| destination))
            .map(move |result| Msg::EditableCopyWritten {
                source: source.clone(),
                result: result.unwrap_or_else(|_| Err("The copy was interrupted.".to_string())),
            })
    }

    pub(crate) fn editable_copy_written(
        &mut self,
        source: PathBuf,
        result: Result<PathBuf, String>,
    ) -> Task<Msg> {
        match result {
            // Another document may have been opened while the copy was written.
            Ok(path) if self.model.file_path.as_ref() == Some(&source) => self.open(path),
            Ok(_) => Task::none(),
            Err(reason) => {
                self.model
                    .refuse(format!("The copy could not be saved. {reason}"));
                Task::none()
            }
        }
    }
}
