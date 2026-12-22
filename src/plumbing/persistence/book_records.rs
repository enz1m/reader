//! Finds the notes that belong to a book, wherever the book is opened from.
//!
//! Records live in Reader's data folder. A book is recognised by its content, or by its
//! path outside the sandbox when the content has changed.

use super::annotations_fs::{annotations_directory, annotations_hashed_name, durable_record_at};
use super::bounded_json::{
    MAX_ANNOTATION_JSON_BYTES, MAX_ANNOTATIONS, MAX_BOOKMARKS, decode_annotations,
};
use super::reading::{RawJsonRead, read_raw_json};
use super::*;

/// How many contents and merged records one book remembers.
pub(super) const MAX_REMEMBERED: usize = 64;

fn hex(digest: [u8; 32]) -> String {
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn content_hash(path: &Path) -> Option<String> {
    let mut file = fs::File::open(path).ok()?;
    let mut hasher = openssl::sha::Sha256::new();
    let mut buffer = vec![0; 256 * 1024];
    loop {
        match file.read(&mut buffer).ok()? {
            0 => return Some(hex(hasher.finish())),
            read => hasher.update(&buffer[..read]),
        }
    }
}

// The Documents portal gives the same file a new path for each grant.
pub(crate) fn host_path(source_path: &str) -> String {
    #[cfg(target_os = "linux")]
    {
        let mut value = vec![0; 4 * 1024];
        if let Ok(length) =
            rustix::fs::getxattr(source_path, "user.document-portal.host-path", &mut value)
        {
            let path = String::from_utf8_lossy(&value[..length]);
            let path = path.trim_end_matches('\0');
            if !path.is_empty() {
                return path.to_owned();
            }
        }
    }
    canonical_key(source_path)
}

pub(crate) struct BookIdentity {
    host_path: String,
    content: Option<String>,
}

impl BookIdentity {
    pub(crate) fn from_path(source_path: &str) -> Self {
        Self {
            host_path: host_path(source_path),
            content: None,
        }
    }

    pub(crate) fn read(source_path: &str) -> Self {
        Self {
            content: content_hash(Path::new(source_path)),
            ..Self::from_path(source_path)
        }
    }

    fn rank(&self, file: &AnnotationsFile) -> u8 {
        if self
            .content
            .as_ref()
            .is_some_and(|content| file.content_hashes.contains(content))
        {
            return 2;
        }
        let known = if file.host_path.is_empty() {
            &host_path(&file.source_path)
        } else {
            &file.host_path
        };
        u8::from(*known == self.host_path)
    }

    fn stamp(&self, file: &mut AnnotationsFile) -> bool {
        let moved = file.host_path != self.host_path;
        if moved {
            file.host_path.clone_from(&self.host_path);
        }
        self.content
            .as_ref()
            .is_some_and(|content| remember(&mut file.content_hashes, content))
            || moved
    }
}

fn remember(known: &mut Vec<String>, digest: &str) -> bool {
    if known.last().is_some_and(|last| last == digest) {
        return false;
    }
    known.retain(|other| other != digest);
    known.push(digest.to_owned());
    let excess = known.len().saturating_sub(MAX_REMEMBERED);
    known.drain(..excess);
    true
}

struct Record {
    path: PathBuf,
    digest: String,
    file: AnnotationsFile,
}

fn read_record(path: PathBuf) -> Option<Record> {
    let RawJsonRead::Body(bytes, _) = read_raw_json(&path, MAX_ANNOTATION_JSON_BYTES) else {
        return None;
    };
    Some(Record {
        file: decode_annotations(&bytes).ok()?,
        digest: hex(openssl::sha::sha256(&bytes)),
        path,
    })
}

fn sidecar(source: &Path) -> PathBuf {
    source.with_extension(format!(
        "{}.annotations.json",
        source
            .extension()
            .and_then(|extension| extension.to_str())
            .unwrap_or("bin")
    ))
}

// Earlier versions saved beside the book. Through the Documents portal that left the notes
// under a hidden temporary name.
fn records_beside(source: &Path) -> Vec<Record> {
    let sidecar = sidecar(source);
    let mut paths = Vec::new();
    if let (Some(parent), Some(name)) = (sidecar.parent(), sidecar.file_name())
        && let Ok(entries) = fs::read_dir(parent)
    {
        let mut stray = OsString::from(".xdp-");
        stray.push(name);
        paths = entries
            .flatten()
            .filter(|entry| {
                entry
                    .file_name()
                    .as_encoded_bytes()
                    .starts_with(stray.as_encoded_bytes())
            })
            .map(|entry| entry.path())
            .take(MAX_REMEMBERED / 2)
            .collect();
        paths.sort();
    }
    paths.push(sidecar);
    paths.into_iter().filter_map(read_record).collect()
}

fn same_annotation(left: &Annotation, right: &Annotation) -> bool {
    if !left.created.is_empty() && left.created == right.created {
        return true;
    }
    match (&left.pdf_binding, &right.pdf_binding) {
        (Some(left), Some(right)) => left.native_id == right.native_id,
        _ => {
            (left.page, &left.kind, &left.text, &left.position)
                == (right.page, &right.kind, &right.text, &right.position)
                && left.note == right.note
        }
    }
}

// Adds what `older` has and `file` lacks. Each record is merged once, so a note that is
// deleted later stays deleted.
fn carry_over(file: &mut AnnotationsFile, older: &Record) -> bool {
    if file.merged_records.contains(&older.digest)
        || file.annotations.len() + older.file.annotations.len() > MAX_ANNOTATIONS
        || file.bookmarks.len() + older.file.bookmarks.len() > MAX_BOOKMARKS
    {
        return false;
    }
    for annotation in &older.file.annotations {
        if file
            .annotations
            .iter()
            .any(|known| same_annotation(known, annotation))
        {
            continue;
        }
        let next_id = file
            .annotations
            .iter()
            .map(|known| known.id.saturating_add(1))
            .fold(file.next_id.max(1), u64::max);
        file.annotations.push(Annotation {
            id: next_id,
            ..annotation.clone()
        });
        file.next_id = next_id + 1;
    }
    for bookmark in &older.file.bookmarks {
        if !is_bookmarked(file, bookmark.page) {
            file.bookmarks.push(bookmark.clone());
        }
    }
    file.bookmarks.sort_by_key(|bookmark| bookmark.page);
    remember(&mut file.merged_records, &older.digest)
}

/// Every readable record in Reader's data folder.
pub(crate) struct BookRecords {
    directory: PathBuf,
    records: Vec<Record>,
}

impl BookRecords {
    pub(crate) fn read(
        data_resolver: &AppDataResolver,
        annotations_root: Option<&Path>,
    ) -> Result<Self, String> {
        let directory = annotations_directory(data_resolver, annotations_root)?;
        let entries = match fs::read_dir(&directory) {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Self {
                    directory,
                    records: Vec::new(),
                });
            }
            Err(error) => return Err(error.to_string()),
        };
        let records = entries
            .flatten()
            .filter(|entry| {
                let name = entry.file_name();
                let name = name.to_string_lossy();
                name.starts_with("annotations-") && name.ends_with(".json")
            })
            .filter_map(|entry| read_record(entry.path()))
            .collect();
        Ok(Self { directory, records })
    }

    // The record in use comes first. It stays first once it has absorbed the others.
    fn matching(&self, book: &BookIdentity) -> Vec<&Record> {
        let ranked: Vec<_> = self
            .records
            .iter()
            .map(|record| (book.rank(&record.file), record))
            .collect();
        let best = ranked.iter().map(|(rank, _)| *rank).max().unwrap_or(0);
        let mut matching: Vec<_> = ranked
            .into_iter()
            .filter(|(rank, _)| best > 0 && *rank == best)
            .map(|(_, record)| record)
            .collect();
        matching.sort_by_key(|record| {
            (
                std::cmp::Reverse(record.file.merged_records.len()),
                &record.path,
            )
        });
        matching
    }

    pub(crate) fn destination(&self, book: &BookIdentity) -> PathBuf {
        if let Some(record) = self.matching(book).first() {
            return record.path.clone();
        }
        let name = annotations_hashed_name(&book.host_path);
        let mut path = self.directory.join(&name);
        let mut copy = 1;
        // A readable record that does not match belongs to a book that was here before.
        while self.records.iter().any(|record| record.path == path) {
            copy += 1;
            path = self
                .directory
                .join(name.replace(".json", &format!("-{copy}.json")));
        }
        path
    }

    /// Brings `file` up to date for this book. Returns whether it needs saving.
    pub(crate) fn complete(
        &self,
        source_path: &str,
        book: &BookIdentity,
        file: &mut AnnotationsFile,
    ) -> bool {
        file.source_path = source_path.to_owned();
        let mut changed = book.stamp(file);
        for older in self.matching(book).into_iter().skip(1) {
            changed |= carry_over(file, older);
        }
        for older in records_beside(Path::new(source_path)) {
            changed |= carry_over(file, &older);
        }
        changed && !(file.annotations.is_empty() && file.bookmarks.is_empty())
    }

    pub(crate) fn bookmark_count(&self, source_path: &str) -> Option<usize> {
        let book = BookIdentity::from_path(source_path);
        if let Some(record) = self.matching(&book).first() {
            return Some(record.file.bookmarks.len());
        }
        if durable_record_at(&self.destination(&book)) {
            return None;
        }
        Some(
            read_record(sidecar(Path::new(source_path)))
                .map_or(0, |record| record.file.bookmarks.len()),
        )
    }
}

/// Whether `new_path` refers to the same book as an unavailable `old_path`.
///
/// Uses saved content hashes from book records when one exists for `old_path`;
/// otherwise requires the same file name.
pub(crate) fn is_same_book(
    data_resolver: &AppDataResolver,
    annotations_root: Option<&Path>,
    old_path: &str,
    new_path: &Path,
) -> bool {
    let old_hashes = BookRecords::read(data_resolver, annotations_root)
        .ok()
        .map(|records| {
            let old_book = BookIdentity::from_path(old_path);
            records
                .matching(&old_book)
                .into_iter()
                .flat_map(|record| record.file.content_hashes.iter().cloned())
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    if !old_hashes.is_empty() {
        return content_hash(new_path)
            .is_some_and(|digest| old_hashes.iter().any(|known| known == &digest));
    }
    Path::new(old_path)
        .file_name()
        .is_some_and(|old_name| new_path.file_name() == Some(old_name))
}

/// Reader writes highlights into the PDF, so its content is read again with each save.
pub(crate) fn with_current_content(
    source_path: &str,
    file: &Arc<AnnotationsFile>,
) -> Arc<AnnotationsFile> {
    let source = Path::new(source_path);
    let mut file = Arc::clone(file);
    if source
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("pdf"))
        && let Some(content) = content_hash(source)
        && file.content_hashes.last() != Some(&content)
    {
        remember(&mut Arc::make_mut(&mut file).content_hashes, &content);
    }
    file
}
