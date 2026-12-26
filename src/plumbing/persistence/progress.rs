//! Progress records and recent books.

use super::*;

/// The map key under which a document's progress is stored: its canonicalised
/// absolute path, so the same file opened via different relative paths or
/// symlinks resolves to one library entry. Falls back to the raw path when the
/// file cannot be canonicalised (e.g. it no longer exists).
pub fn canonical_key(path: &str) -> String {
    Path::new(path)
        .canonicalize()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_else(|_| path.to_string())
}

/// Look up a document's saved progress by path (via [`canonical_key`]).
pub fn get_progress(state: &AppState, path: &str) -> Option<ProgressRecord> {
    state.files.get(&canonical_key(path)).cloned()
}

/// Record (or overwrite) a document's progress, keyed by [`canonical_key`].
pub fn set_progress(state: &mut AppState, path: &str, record: ProgressRecord) {
    state.files.insert(canonical_key(path), record);
}

/// A summary of one recently-opened book — everything the welcome UI needs
/// to render a "Continue reading" card without reloading the source file.
///
/// `path` is the canonical path used to reopen. `progress_percentage` is a 0..1 float
/// derived from `(page + 1) / total`.
#[derive(Clone, Debug, PartialEq)]
pub struct RecentBook {
    pub path: String,
    pub title: String,
    pub author: String,
    pub page: usize,
    pub total: usize,
    pub progress_percentage: f32,
    pub last_opened: String,
    pub bookmark_count: usize,
    pub format: String,
    /// True when the file no longer exists at `path`; the UI greys the card and offers
    /// removal.
    pub file_missing: bool,
    /// Accumulated reading time in seconds.
    pub reading_time_secs: u64,
}

/// Return the `limit` most-recently-opened books from `state`, sorted
/// newest-first by `last_opened`. Records with an empty `last_opened`
/// timestamp sort last.
///
/// `bookmark_count_of` is a callback so this function stays IO-free (the
/// caller passes `|path| load_annotations(path).bookmarks.len()`). Same
/// contract for `file_exists`, so tests can inject a fake fs.
pub fn recent_books<F, G>(
    state: &AppState,
    limit: usize,
    mut bookmark_count_of: F,
    mut file_exists: G,
) -> Vec<RecentBook>
where
    F: FnMut(&str) -> usize,
    G: FnMut(&str) -> bool,
{
    if limit == 0 {
        return Vec::new();
    }
    let mut entries: Vec<(&String, &ProgressRecord)> = state.files.iter().collect();
    // Sort by last_opened DESC. Empty strings sort last.
    entries.sort_by(|a, b| {
        let ka = if a.1.last_opened.is_empty() {
            ""
        } else {
            &a.1.last_opened
        };
        let kb = if b.1.last_opened.is_empty() {
            ""
        } else {
            &b.1.last_opened
        };
        kb.cmp(ka)
    });
    entries
        .into_iter()
        .take(limit)
        .map(|(path, rec)| {
            // Progress: percentage complete based on 1-indexed page position.
            // Reader-app stores `page` 0-indexed; the "N / M" reader convention
            // is 1-indexed so a fresh file on page 0 reads as "1 / N".
            let percentage = if rec.total > 0 {
                ((rec.page + 1) as f32 / rec.total as f32).clamp(0.0, 1.0)
            } else {
                0.0
            };
            RecentBook {
                path: path.clone(),
                title: rec.title.clone(),
                author: rec.author.clone(),
                page: rec.page,
                total: rec.total,
                progress_percentage: percentage,
                last_opened: rec.last_opened.clone(),
                bookmark_count: bookmark_count_of(path),
                format: rec.format.clone(),
                file_missing: !file_exists(path),
                reading_time_secs: rec.reading_time_secs.unwrap_or(0),
            }
        })
        .collect()
}

/// Remove a book from the recents list. No-op if the path is unknown.
/// Returns true when a record was removed.
pub fn remove_recent(state: &mut AppState, path: &str) -> bool {
    state.files.remove(&canonical_key(path)).is_some()
}

pub(crate) fn reuse_progress_by_host_path(
    state: &mut AppState,
    new_key: &str,
    target_host_path: &str,
) -> bool {
    if target_host_path.is_empty() || state.files.contains_key(new_key) {
        return false;
    }
    let matched_key = state
        .files
        .iter()
        .filter(|(_, record)| !record.host_path.is_empty() && record.host_path == target_host_path)
        .chain(state.files.iter().filter(|(key, record)| {
            record.host_path.is_empty() && book_records::host_path(key) == target_host_path
        }))
        .max_by(|(ka, ra), (kb, rb)| ra.last_opened.cmp(&rb.last_opened).then_with(|| ka.cmp(kb)))
        .map(|(key, _)| key.clone());
    let Some(old_key) = matched_key else {
        return false;
    };
    if let Some(mut record) = state.files.remove(&old_key) {
        record.host_path = target_host_path.to_owned();
        state.files.insert(new_key.to_owned(), record);
        return true;
    }
    false
}

#[cfg(test)]
mod host_path_tests {
    use super::*;

    #[test]
    fn reuses_existing_entry_only_for_matching_host_path() {
        let mut state = AppState::default();
        state.files.insert(
            "/run/flatpak/doc/grant-1/book.pdf".into(),
            ProgressRecord {
                page: 7,
                total: 20,
                last_opened: "2026-01-02T00:00:00Z".into(),
                title: "Book".into(),
                format: "pdf".into(),
                reading_time_secs: Some(90),
                host_path: "/books/book.pdf".into(),
                ..Default::default()
            },
        );
        state.files.insert(
            "/run/flatpak/doc/grant-other/copy.pdf".into(),
            ProgressRecord {
                page: 2,
                total: 20,
                last_opened: "2026-01-01T00:00:00Z".into(),
                title: "Book".into(),
                format: "pdf".into(),
                host_path: "/books/copy.pdf".into(),
                ..Default::default()
            },
        );

        assert!(reuse_progress_by_host_path(
            &mut state,
            "/run/flatpak/doc/grant-2/book.pdf",
            "/books/book.pdf",
        ));
        assert_eq!(state.files.len(), 2);
        assert!(
            !state
                .files
                .contains_key("/run/flatpak/doc/grant-1/book.pdf")
        );
        let reused = &state.files["/run/flatpak/doc/grant-2/book.pdf"];
        assert_eq!(reused.page, 7);
        assert_eq!(reused.reading_time_secs, Some(90));
        assert_eq!(reused.host_path, "/books/book.pdf");

        assert!(!reuse_progress_by_host_path(
            &mut state,
            "/run/flatpak/doc/grant-3/copy2.pdf",
            "/books/copy2.pdf",
        ));
        assert!(!reuse_progress_by_host_path(
            &mut state,
            "/run/flatpak/doc/grant-4/book.pdf",
            "/run/flatpak/doc/grant-4/book.pdf",
        ));
        assert_eq!(state.files.len(), 2);
    }
}
