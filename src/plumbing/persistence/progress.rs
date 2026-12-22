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

/// Read the Flatpak document portal's `user.document-portal.host-path` xattr, if present.
#[cfg(target_os = "linux")]
#[allow(unsafe_code)]
pub fn document_portal_host_path(path: &str) -> Option<String> {
    use std::ffi::CString;
    unsafe extern "C" {
        fn getxattr(
            path: *const std::ffi::c_char,
            name: *const std::ffi::c_char,
            value: *mut std::ffi::c_void,
            size: usize,
        ) -> isize;
    }
    let c_path = CString::new(path).ok()?;
    let c_attr = CString::new("user.document-portal.host-path").ok()?;
    let size = unsafe { getxattr(c_path.as_ptr(), c_attr.as_ptr(), std::ptr::null_mut(), 0) };
    if size <= 0 || size > 64 * 1024 {
        return None;
    }
    let mut buf = vec![0u8; size as usize];
    let read = unsafe {
        getxattr(
            c_path.as_ptr(),
            c_attr.as_ptr(),
            buf.as_mut_ptr().cast(),
            buf.len(),
        )
    };
    if read <= 0 {
        return None;
    }
    buf.truncate(read as usize);
    while buf.last() == Some(&0) {
        buf.pop();
    }
    let value = String::from_utf8(buf).ok()?;
    (!value.is_empty()).then_some(value)
}

#[cfg(not(target_os = "linux"))]
pub fn document_portal_host_path(_path: &str) -> Option<String> {
    None
}

/// Compute a streaming SHA-256 hex digest of a file's bytes for deduplication.
pub fn file_content_hash(path: &str) -> Option<String> {
    use std::io::Read;
    let mut file = std::fs::File::open(path).ok()?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf).ok()?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Some(hasher.finish_hex())
}

struct Sha256 {
    state: [u32; 8],
    buf: [u8; 64],
    buf_len: usize,
    total_bits: u64,
}

impl Sha256 {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];

    fn new() -> Self {
        Self {
            state: [
                0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c,
                0x1f83d9ab, 0x5be0cd19,
            ],
            buf: [0; 64],
            buf_len: 0,
            total_bits: 0,
        }
    }

    fn compress(&mut self, block: &[u8; 64]) {
        let mut w = [0u32; 64];
        for (slot, chunk) in w.iter_mut().zip(block.as_chunks::<4>().0) {
            *slot = u32::from_be_bytes(*chunk);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = self.state;
        for (&k, &word) in Self::K.iter().zip(w.iter()) {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = h
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(k)
                .wrapping_add(word);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        let delta = [a, b, c, d, e, f, g, h];
        for (s, d) in self.state.iter_mut().zip(delta) {
            *s = s.wrapping_add(d);
        }
    }

    fn update(&mut self, mut data: &[u8]) {
        self.total_bits = self.total_bits.wrapping_add((data.len() as u64) * 8);
        if self.buf_len > 0 {
            let need = 64 - self.buf_len;
            let take = need.min(data.len());
            self.buf[self.buf_len..self.buf_len + take].copy_from_slice(&data[..take]);
            self.buf_len += take;
            data = &data[take..];
            if self.buf_len == 64 {
                let block = self.buf;
                self.compress(&block);
                self.buf_len = 0;
            }
        }
        while data.len() >= 64 {
            let block: [u8; 64] = data[..64].try_into().unwrap();
            self.compress(&block);
            data = &data[64..];
        }
        if !data.is_empty() {
            self.buf[..data.len()].copy_from_slice(data);
            self.buf_len = data.len();
        }
    }

    fn finish_hex(mut self) -> String {
        let bits = self.total_bits;
        self.buf[self.buf_len] = 0x80;
        self.buf_len += 1;
        if self.buf_len > 56 {
            self.buf[self.buf_len..64].fill(0);
            let block = self.buf;
            self.compress(&block);
            self.buf_len = 0;
        }
        self.buf[self.buf_len..56].fill(0);
        self.buf[56..64].copy_from_slice(&bits.to_be_bytes());
        let block = self.buf;
        self.compress(&block);
        let mut out = String::with_capacity(64);
        for word in self.state {
            use std::fmt::Write;
            let _ = write!(&mut out, "{word:08x}");
        }
        out
    }
}

/// Cached identity for an opened document, computed once per open on a worker thread.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DocumentIdentity {
    pub host_path: Option<String>,
    pub content_hash: Option<String>,
}

impl DocumentIdentity {
    /// Compute the document identity on a background worker thread.
    pub fn from_path(path: &Path) -> Self {
        let path_str = path.to_string_lossy();
        Self {
            host_path: document_portal_host_path(&path_str),
            content_hash: file_content_hash(&path_str),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.host_path.is_none() && self.content_hash.is_none()
    }
}

fn record_matches_identity(
    existing_key: &str,
    existing: &ProgressRecord,
    host_path: Option<&str>,
    content_hash: Option<&str>,
) -> bool {
    if let Some(hp) = host_path
        && (existing.host_path.as_deref() == Some(hp) || existing_key == hp)
    {
        return true;
    }
    if let Some(hash) = content_hash
        && existing.content_hash.as_deref() == Some(hash)
    {
        return true;
    }
    false
}

fn position_rank(record: &ProgressRecord) -> (usize, usize, usize, &str) {
    let (para, offset) = record
        .epub_anchor
        .as_ref()
        .map(|a| (a.paragraph, a.char_offset))
        .unwrap_or((0, 0));
    (record.page, para, offset, record.last_opened.as_str())
}

/// Merge multiple progress records for the same document, keeping the furthest
/// reading position, non-empty metadata, and accumulated reading time.
pub fn merge_progress_records(records: &[&ProgressRecord]) -> ProgressRecord {
    let mut ordered: Vec<&ProgressRecord> = records.to_vec();
    ordered.sort_by(|a, b| position_rank(b).cmp(&position_rank(a)));
    let Some(&furthest) = ordered.first() else {
        return ProgressRecord::default();
    };
    let mut merged = furthest.clone();
    let mut total_reading_time: u64 = 0;
    for rec in &ordered {
        total_reading_time = total_reading_time.saturating_add(rec.reading_time_secs.unwrap_or(0));
        if merged.total == 0 && rec.total > 0 {
            merged.total = rec.total;
        }
        if merged.title.is_empty() && !rec.title.is_empty() {
            merged.title = rec.title.clone();
        }
        if merged.author.is_empty() && !rec.author.is_empty() {
            merged.author = rec.author.clone();
        }
        if merged.format.is_empty() && !rec.format.is_empty() {
            merged.format = rec.format.clone();
        }
        if merged.epub_font_size.is_none() {
            merged.epub_font_size = rec.epub_font_size;
        }
        if merged.epub_line_spacing.is_none() {
            merged.epub_line_spacing = rec.epub_line_spacing;
        }
        if merged.epub_dark_theme.is_none() {
            merged.epub_dark_theme = rec.epub_dark_theme;
        }
        if merged.epub_theme.is_none() {
            merged.epub_theme = rec.epub_theme.clone();
        }
        if merged.epub_view_mode.is_none() {
            merged.epub_view_mode = rec.epub_view_mode.clone();
        }
        if merged.epub_anchor.is_none() {
            merged.epub_anchor = rec.epub_anchor;
        }
        if merged.host_path.is_none() {
            merged.host_path = rec.host_path.clone();
        }
        if merged.content_hash.is_none() {
            merged.content_hash = rec.content_hash.clone();
        }
        if rec.last_opened.as_str() > merged.last_opened.as_str() {
            merged.last_opened = rec.last_opened.clone();
        }
    }
    if total_reading_time > 0 || ordered.iter().any(|r| r.reading_time_secs.is_some()) {
        merged.reading_time_secs = Some(total_reading_time);
    }
    merged
}

/// Find the best matching progress record for `path` and `identity` using only
/// in-memory state (never hashes files on the UI thread).
pub fn find_matching_progress(
    state: &AppState,
    path: &str,
    identity: &DocumentIdentity,
) -> Option<ProgressRecord> {
    let key = canonical_key(path);
    let mut matches: Vec<&ProgressRecord> = Vec::new();
    for (existing_key, rec) in &state.files {
        if existing_key == &key
            || record_matches_identity(
                existing_key,
                rec,
                identity.host_path.as_deref(),
                identity.content_hash.as_deref(),
            )
            || rec.host_path.as_deref() == Some(key.as_str())
        {
            matches.push(rec);
        }
    }
    (!matches.is_empty()).then(|| merge_progress_records(&matches))
}

/// Return all keys in `state.files` other than `canonical_key(path)` that match
/// the same document identity (purely in-memory).
pub fn find_matching_duplicate_keys(
    state: &AppState,
    path: &str,
    identity: &DocumentIdentity,
) -> Vec<String> {
    let key = canonical_key(path);
    let mut duplicates: Vec<String> = state
        .files
        .iter()
        .filter(|(existing_key, rec)| {
            existing_key.as_str() != key.as_str()
                && (record_matches_identity(
                    existing_key,
                    rec,
                    identity.host_path.as_deref(),
                    identity.content_hash.as_deref(),
                ) || rec.host_path.as_deref() == Some(key.as_str()))
        })
        .map(|(k, _)| k.clone())
        .collect();
    duplicates.sort();
    duplicates
}

/// Look up a document's saved progress by path (via [`canonical_key`]) or
/// matching in-memory host path. Never hashes files synchronously.
pub fn get_progress(state: &AppState, path: &str) -> Option<ProgressRecord> {
    find_matching_progress(state, path, &DocumentIdentity::default())
}

/// Record (or overwrite) a document's progress, keyed by [`canonical_key`].
/// Never removes duplicate keys (removal happens only after merged annotations
/// are durably saved on disk) and never performs file hashing on the caller thread.
pub fn set_progress(state: &mut AppState, path: &str, record: ProgressRecord) {
    state.files.insert(canonical_key(path), record);
}

/// Remove `duplicate_keys` from `state.files` and fold their furthest progress,
/// metadata, and accumulated reading time into `target_key`. Call only after
/// merged annotations are durably on disk.
pub fn collapse_duplicate_entries(
    state: &mut AppState,
    target_key: &str,
    duplicate_keys: &[String],
) -> bool {
    let mut records: Vec<ProgressRecord> = Vec::new();
    if let Some(current) = state.files.get(target_key) {
        records.push(current.clone());
    }
    let mut removed_any = false;
    for dup in duplicate_keys {
        if dup == target_key {
            continue;
        }
        if let Some(old) = state.files.remove(dup) {
            records.push(old);
            removed_any = true;
        }
    }
    if !records.is_empty() {
        let refs: Vec<&ProgressRecord> = records.iter().collect();
        let merged = merge_progress_records(&refs);
        state.files.insert(target_key.to_owned(), merged);
    }
    removed_any
}

fn annotation_signature(a: &Annotation) -> (usize, &str, &str, &str, &str, &str, &str) {
    (
        a.page,
        a.kind.as_str(),
        a.text.as_str(),
        a.color.as_str(),
        a.position.as_str(),
        a.style.as_str(),
        a.note.as_str(),
    )
}

/// Merge two annotation sidecars into one, keeping every unique annotation and
/// bookmark from both without dropping any. Reassigns colliding IDs cleanly.
pub fn merge_annotations_files(
    target_source_path: &str,
    base: &AnnotationsFile,
    incoming: &AnnotationsFile,
) -> AnnotationsFile {
    let mut merged = AnnotationsFile {
        version: base.version.max(incoming.version).max(JSON_STATE_VERSION),
        source_path: canonical_key(target_source_path),
        annotations: base.annotations.clone(),
        next_id: base.next_id.max(incoming.next_id).max(1),
        bookmarks: base.bookmarks.clone(),
    };
    let mut used_ids: std::collections::HashSet<u64> =
        merged.annotations.iter().map(|a| a.id).collect();
    if let Some(max_id) = used_ids.iter().copied().max() {
        merged.next_id = merged.next_id.max(max_id.saturating_add(1));
    }
    for ann in &incoming.annotations {
        let already_present = merged
            .annotations
            .iter()
            .any(|existing| annotation_signature(existing) == annotation_signature(ann));
        if already_present {
            continue;
        }
        let mut copy = ann.clone();
        if used_ids.contains(&copy.id) {
            copy.id = merged.next_id;
            merged.next_id = merged.next_id.saturating_add(1);
        }
        used_ids.insert(copy.id);
        merged.next_id = merged.next_id.max(copy.id.saturating_add(1));
        merged.annotations.push(copy);
    }
    for bm in &incoming.bookmarks {
        if let Some(existing) = merged
            .bookmarks
            .iter_mut()
            .find(|existing| existing.page == bm.page && existing.label == bm.label)
        {
            if existing.created.is_empty() && !bm.created.is_empty() {
                existing.created = bm.created.clone();
            }
            continue;
        }
        merged.bookmarks.push(bm.clone());
    }
    merged
}

/// Merge annotations and bookmarks from `duplicate_keys` into `target_path`'s
/// sidecar, writing the merged destination sidecar atomically before returning.
/// Source duplicate sidecars are never deleted here, so an interruption at any
/// point leaves all annotations recoverable.
/// Read-only load of duplicate keys' annotation sidecars on a worker thread.
/// Returns `Err` if any duplicate sidecar is unreadable or in recovery, so callers
/// never drop unreachable highlights.
pub(crate) fn read_duplicate_annotations(
    duplicate_keys: &[String],
    resolver: &XdgResolver,
    data_resolver: &AppDataResolver,
    annotations_root: Option<&Path>,
) -> Result<Vec<(String, Option<PathBuf>, AnnotationsFile)>, String> {
    let mut loaded = Vec::with_capacity(duplicate_keys.len());
    for dup_key in duplicate_keys {
        let dup_opened = annotations_io::open_annotations_authority_with_data(
            dup_key,
            resolver,
            data_resolver,
            annotations_root,
        );
        match dup_opened.load {
            AuthorityLoad::Loaded(file) => {
                let sidecar = dup_opened.authority.map(|a| a.destination);
                loaded.push((dup_key.clone(), sidecar, file));
            }
            AuthorityLoad::Missing(file) => {
                loaded.push((dup_key.clone(), None, file));
            }
            AuthorityLoad::Recovery { .. } | AuthorityLoad::Unavailable(_) => {
                return Err(format!("duplicate annotation sidecar unavailable for {dup_key}"));
            }
        }
    }
    Ok(loaded)
}

/// Remove superseded duplicate annotation sidecars, never touching `target_sidecar`.
pub(crate) fn remove_superseded_sidecars(
    sidecar_paths: &[PathBuf],
    target_sidecar: Option<&Path>,
) {
    for path in sidecar_paths {
        if target_sidecar.is_some_and(|target| target == path.as_path()) {
            continue;
        }
        let _ = std::fs::remove_file(path);
    }
}

/// Merge annotations and bookmarks from `duplicate_keys` into `target_path`'s
/// sidecar, writing the merged destination sidecar atomically before returning.
/// Returns the target sidecar path and the list of old duplicate sidecar paths
/// that may be removed only AFTER the deduplicated library is durably saved.
pub(crate) fn merge_duplicate_annotations_to_target(
    target_path: &str,
    duplicate_keys: &[String],
    resolver: &XdgResolver,
    data_resolver: &AppDataResolver,
    annotations_root: Option<&Path>,
) -> Result<(Option<PathBuf>, Vec<PathBuf>), String> {
    let target_opened = annotations_io::open_annotations_authority_with_data(
        target_path,
        resolver,
        data_resolver,
        annotations_root,
    );
    let target_sidecar = target_opened.authority.as_ref().map(|a| a.destination.clone());
    let mut merged = match target_opened.load {
        AuthorityLoad::Loaded(file) | AuthorityLoad::Missing(file) => file,
        AuthorityLoad::Recovery { .. } | AuthorityLoad::Unavailable(_) => {
            return Err("target annotation sidecar unavailable".into());
        }
    };
    merged.source_path = canonical_key(target_path);

    let duplicates =
        read_duplicate_annotations(duplicate_keys, resolver, data_resolver, annotations_root)?;
    let mut contributed = false;
    let mut old_sidecars = Vec::new();
    for (_, sidecar, dup_file) in duplicates {
        if let Some(path) = sidecar {
            old_sidecars.push(path);
        }
        if dup_file.annotations.is_empty() && dup_file.bookmarks.is_empty() {
            continue;
        }
        let before_anns = merged.annotations.len();
        let before_bms = merged.bookmarks.len();
        merged = merge_annotations_files(target_path, &merged, &dup_file);
        if merged.annotations.len() != before_anns || merged.bookmarks.len() != before_bms {
            contributed = true;
        }
    }

    if contributed {
        target_opened
            .store
            .save_blocking(&merged)
            .map_err(|error| error.to_string())?;
    }
    Ok((target_sidecar, old_sidecars))
}

/// Deduplicate a library that already contains duplicate entries sharing a real
/// document identity (`host_path` or `content_hash`).
///
/// For each duplicate group:
/// 1. Merges annotations and bookmarks from every duplicate into the winning
///    entry's sidecar and persists it atomically FIRST.
/// 2. Only after the merged annotations are durably written does it collapse
///    the duplicate entries in `state.files` into one record keeping the
///    furthest reading position.
///
/// If step 1 fails (e.g. crash or I/O error), `state.files` is left untouched
/// for that group so nothing is lost.
pub fn deduplicate_library_with_annotations(
    state: &mut AppState,
    resolver: &XdgResolver,
    data_resolver: &AppDataResolver,
    annotations_root: Option<&Path>,
) -> Result<Vec<(String, Vec<String>, Option<PathBuf>, Vec<PathBuf>)>, String> {
    let mut keys: Vec<String> = state.files.keys().cloned().collect();
    keys.sort();
    let n = keys.len();
    let mut parent: Vec<usize> = (0..n).collect();
    fn find(parent: &mut [usize], mut x: usize) -> usize {
        while parent[x] != x {
            parent[x] = parent[parent[x]];
            x = parent[x];
        }
        x
    }
    fn union(parent: &mut [usize], a: usize, b: usize) {
        let ra = find(parent, a);
        let rb = find(parent, b);
        if ra != rb {
            parent[rb] = ra;
        }
    }

    for i in 0..n {
        for j in (i + 1)..n {
            let ki = &keys[i];
            let kj = &keys[j];
            let ri = &state.files[ki];
            let rj = &state.files[kj];
            let same_host = match (&ri.host_path, &rj.host_path) {
                (Some(a), Some(b)) => a == b,
                (Some(a), None) => a == kj,
                (None, Some(b)) => b == ki,
                (None, None) => false,
            };
            let same_hash = matches!(
                (&ri.content_hash, &rj.content_hash),
                (Some(a), Some(b)) if a == b
            );
            if same_host || same_hash {
                union(&mut parent, i, j);
            }
        }
    }

    let mut groups: std::collections::BTreeMap<usize, Vec<String>> =
        std::collections::BTreeMap::new();
    for (idx, key) in keys.into_iter().enumerate() {
        groups.entry(find(&mut parent, idx)).or_default().push(key);
    }

    let mut merged_groups = Vec::new();
    for (_, mut group_keys) in groups {
        if group_keys.len() <= 1 {
            continue;
        }
        // Prefer an existing path on disk, then latest last_opened, then furthest position.
        group_keys.sort_by(|a, b| {
            let a_exists = Path::new(a).exists();
            let b_exists = Path::new(b).exists();
            let ra = &state.files[a];
            let rb = &state.files[b];
            b_exists
                .cmp(&a_exists)
                .then_with(|| rb.last_opened.cmp(&ra.last_opened))
                .then_with(|| position_rank(rb).cmp(&position_rank(ra)))
                .then_with(|| a.cmp(b))
        });
        let winner = group_keys[0].clone();
        let duplicates: Vec<String> = group_keys[1..].to_vec();

        // Step 1: Durably merge annotations to the winner sidecar BEFORE removing duplicates.
        let (target_sidecar, old_sidecars) = merge_duplicate_annotations_to_target(
            &winner,
            &duplicates,
            resolver,
            data_resolver,
            annotations_root,
        )?;

        // Step 2: Collapse library records keeping the furthest reading position.
        let records: Vec<&ProgressRecord> = group_keys
            .iter()
            .filter_map(|k| state.files.get(k))
            .collect();
        let merged_record = merge_progress_records(&records);
        for dup in &duplicates {
            state.files.remove(dup);
        }
        state.files.insert(winner.clone(), merged_record);
        merged_groups.push((winner, duplicates, target_sidecar, old_sidecars));
    }

    Ok(merged_groups)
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


#[cfg(test)]
mod deduplication_tests {
    use super::*;
    use enzui_iced_core::persist::Persistable;
    use std::fs;

    fn test_resolvers(root: &Path) -> (XdgResolver, AppDataResolver, PathBuf) {
        let config_dir = root.join("config");
        let data_dir = root.join("data");
        let ann_dir = root.join("annotations");
        fs::create_dir_all(&config_dir).unwrap();
        fs::create_dir_all(&data_dir).unwrap();
        fs::create_dir_all(&ann_dir).unwrap();
        let xdg = XdgResolver::new(Some(config_dir), Some(root.join("state")), Some(root.join("cache")), Some(root.to_path_buf()));
        let data = AppDataResolver::new(Some(data_dir), Some(root.to_path_buf()));
        (xdg, data, ann_dir)
    }

    fn make_annotation(id: u64, page: usize, text: &str) -> Annotation {
        Annotation {
            id,
            page,
            kind: "highlight".into(),
            text: text.into(),
            color: "yellow".into(),
            created: "2026-12-21T10:00:00Z".into(),
            position: format!("rect:{page};0.1000,0.1000,0.5000,0.0500"),
            style: "highlight".into(),
            note: String::new(),
            pdf_binding: None,
            quads: Vec::new(),
        }
    }

    fn make_bookmark(page: usize, label: &str) -> BookmarkRecord {
        BookmarkRecord {
            page,
            label: label.into(),
            created: "2026-12-21T10:00:00Z".into(),
        }
    }

    #[test]
    fn duplicate_library_entries_merge_furthest_position_and_all_annotations() {
        let temp = tempfile::tempdir().unwrap();
        let (xdg, data, ann_dir) = test_resolvers(temp.path());

        let portal_a = temp.path().join("doc-a");
        let portal_b = temp.path().join("doc-b");
        fs::create_dir_all(&portal_a).unwrap();
        fs::create_dir_all(&portal_b).unwrap();
        let file_a = portal_a.join("guide.pdf");
        let file_b = portal_b.join("guide.pdf");
        fs::write(&file_a, b"%PDF-1.4 shared document payload").unwrap();
        fs::write(&file_b, b"%PDF-1.4 shared document payload").unwrap();

        let id_a = DocumentIdentity::from_path(&file_a);
        let id_b = DocumentIdentity::from_path(&file_b);
        assert_eq!(id_a.content_hash, id_b.content_hash);

        let key_a = canonical_key(&file_a.to_string_lossy());
        let key_b = canonical_key(&file_b.to_string_lossy());

        // Write distinct annotations and bookmarks to both duplicate sidecars (including colliding ID 1).
        let opened_a = annotations_io::open_annotations_authority_with_data(
            &key_a,
            &xdg,
            &data,
            Some(&ann_dir),
        );
        opened_a
            .store
            .save_blocking(&AnnotationsFile {
                version: JSON_STATE_VERSION,
                source_path: key_a.clone(),
                annotations: vec![make_annotation(1, 3, "First highlight")],
                next_id: 2,
                bookmarks: vec![make_bookmark(3, "Intro")],
            })
            .unwrap();

        let opened_b = annotations_io::open_annotations_authority_with_data(
            &key_b,
            &xdg,
            &data,
            Some(&ann_dir),
        );
        opened_b
            .store
            .save_blocking(&AnnotationsFile {
                version: JSON_STATE_VERSION,
                source_path: key_b.clone(),
                annotations: vec![make_annotation(1, 9, "Second highlight")],
                next_id: 2,
                bookmarks: vec![make_bookmark(9, "Chapter 4")],
            })
            .unwrap();

        // Populate a library that already has both duplicates at different positions.
        let mut state = AppState::default();
        state.files.insert(
            key_a.clone(),
            ProgressRecord {
                page: 9,
                total: 20,
                last_opened: "2026-12-20T10:00:00Z".into(),
                title: "Guide".into(),
                format: "pdf".into(),
                reading_time_secs: Some(300),
                content_hash: id_a.content_hash.clone(),
                ..Default::default()
            },
        );
        state.files.insert(
            key_b.clone(),
            ProgressRecord {
                page: 3,
                total: 20,
                last_opened: "2026-12-21T10:00:00Z".into(),
                title: "Guide".into(),
                format: "pdf".into(),
                reading_time_secs: Some(120),
                content_hash: id_b.content_hash.clone(),
                ..Default::default()
            },
        );

        let merged =
            deduplicate_library_with_annotations(&mut state, &xdg, &data, Some(&ann_dir)).unwrap();
        assert_eq!(merged.len(), 1);
        assert_eq!(state.files.len(), 1);

        let (winner_key, winner_rec) = state.files.iter().next().unwrap();
        assert_eq!(winner_rec.page, 9, "must keep furthest reading position");
        assert_eq!(winner_rec.reading_time_secs, Some(420));

        // Verify winner sidecar contains BOTH annotations (with distinct IDs) and BOTH bookmarks.
        let winner_ann = annotations_io::open_annotations_authority_with_data(
            winner_key,
            &xdg,
            &data,
            Some(&ann_dir),
        );
        let (ann_file, _) = winner_ann.load.into_parts();
        assert_eq!(ann_file.annotations.len(), 2);
        let texts: std::collections::HashSet<&str> =
            ann_file.annotations.iter().map(|a| a.text.as_str()).collect();
        assert!(texts.contains("First highlight"));
        assert!(texts.contains("Second highlight"));
        let ids: std::collections::HashSet<u64> =
            ann_file.annotations.iter().map(|a| a.id).collect();
        assert_eq!(ids.len(), 2, "colliding annotation IDs must be reassigned");
        assert_eq!(ann_file.bookmarks.len(), 2);
    }

    #[test]
    fn different_books_with_same_filename_stay_separate() {
        let temp = tempfile::tempdir().unwrap();
        let (xdg, data, ann_dir) = test_resolvers(temp.path());

        let dir_a = temp.path().join("shelf-a");
        let dir_b = temp.path().join("shelf-b");
        fs::create_dir_all(&dir_a).unwrap();
        fs::create_dir_all(&dir_b).unwrap();
        let book_a = dir_a.join("manual.pdf");
        let book_b = dir_b.join("manual.pdf");
        fs::write(&book_a, b"%PDF-1.4 book alpha").unwrap();
        fs::write(&book_b, b"%PDF-1.4 book beta").unwrap();

        let id_a = DocumentIdentity::from_path(&book_a);
        let id_b = DocumentIdentity::from_path(&book_b);
        assert_ne!(id_a.content_hash, id_b.content_hash);

        let mut state = AppState::default();
        set_progress(
            &mut state,
            &book_a.to_string_lossy(),
            ProgressRecord {
                page: 2,
                title: "Manual A".into(),
                content_hash: id_a.content_hash,
                ..Default::default()
            },
        );
        set_progress(
            &mut state,
            &book_b.to_string_lossy(),
            ProgressRecord {
                page: 5,
                title: "Manual B".into(),
                content_hash: id_b.content_hash,
                ..Default::default()
            },
        );
        assert_eq!(state.files.len(), 2);

        let merged =
            deduplicate_library_with_annotations(&mut state, &xdg, &data, Some(&ann_dir)).unwrap();
        assert!(merged.is_empty());
        assert_eq!(state.files.len(), 2);
    }

    #[test]
    fn restart_roundtrip_preserves_host_path_and_content_hash() {
        let mut state = AppState::default();
        state.files.insert(
            "/run/flatpak/doc/abc123/book.epub".into(),
            ProgressRecord {
                page: 4,
                total: 12,
                title: "Book".into(),
                format: "epub".into(),
                host_path: Some("/home/user/Books/book.epub".into()),
                content_hash: Some(
                    "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef".into(),
                ),
                ..Default::default()
            },
        );

        let encoded = state.persist_serialize().expect("serialize library");
        let decoded = AppState::persist_deserialize(&encoded).expect("deserialize library");
        let rec = &decoded.files["/run/flatpak/doc/abc123/book.epub"];
        assert_eq!(rec.host_path.as_deref(), Some("/home/user/Books/book.epub"));
        assert_eq!(
            rec.content_hash.as_deref(),
            Some("0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef")
        );
    }

    #[test]
    fn crash_halfway_through_merge_loses_nothing() {
        let temp = tempfile::tempdir().unwrap();
        let (xdg, data, ann_dir) = test_resolvers(temp.path());

        let key_a = "/run/flatpak/doc/aaa/report.pdf".to_string();
        let key_b = "/run/flatpak/doc/bbb/report.pdf".to_string();
        let host = Some("/home/user/Documents/report.pdf".to_string());

        let opened_a = annotations_io::open_annotations_authority_with_data(
            &key_a,
            &xdg,
            &data,
            Some(&ann_dir),
        );
        opened_a
            .store
            .save_blocking(&AnnotationsFile {
                version: JSON_STATE_VERSION,
                source_path: key_a.clone(),
                annotations: vec![make_annotation(1, 2, "Note A")],
                next_id: 2,
                bookmarks: vec![make_bookmark(2, "Mark A")],
            })
            .unwrap();

        let opened_b = annotations_io::open_annotations_authority_with_data(
            &key_b,
            &xdg,
            &data,
            Some(&ann_dir),
        );
        opened_b
            .store
            .save_blocking(&AnnotationsFile {
                version: JSON_STATE_VERSION,
                source_path: key_b.clone(),
                annotations: vec![make_annotation(1, 6, "Note B")],
                next_id: 2,
                bookmarks: vec![make_bookmark(6, "Mark B")],
            })
            .unwrap();

        let mut initial_state = AppState::default();
        initial_state.files.insert(
            key_a.clone(),
            ProgressRecord {
                page: 2,
                last_opened: "2026-12-20T09:00:00Z".into(),
                host_path: host.clone(),
                ..Default::default()
            },
        );
        initial_state.files.insert(
            key_b.clone(),
            ProgressRecord {
                page: 6,
                last_opened: "2026-12-21T09:00:00Z".into(),
                host_path: host,
                ..Default::default()
            },
        );

        // Simulate crash AFTER annotation merge succeeded on disk, BEFORE library.json was saved.
        let mut crashed_state = initial_state.clone();
        let merged = deduplicate_library_with_annotations(
            &mut crashed_state,
            &xdg,
            &data,
            Some(&ann_dir),
        )
        .unwrap();
        assert_eq!(merged.len(), 1);
        // Drop `crashed_state` without saving library.json, then recover from `initial_state`.
        let mut recovered_state = initial_state;
        let recovered = deduplicate_library_with_annotations(
            &mut recovered_state,
            &xdg,
            &data,
            Some(&ann_dir),
        )
        .unwrap();
        assert_eq!(recovered.len(), 1);
        assert_eq!(recovered_state.files.len(), 1);
        let (winner_key, winner_rec) = recovered_state.files.iter().next().unwrap();
        assert_eq!(winner_rec.page, 6);

        let winner_ann = annotations_io::open_annotations_authority_with_data(
            winner_key,
            &xdg,
            &data,
            Some(&ann_dir),
        );
        let (ann_file, _) = winner_ann.load.into_parts();
        assert_eq!(ann_file.annotations.len(), 2, "idempotent replay must not duplicate or drop annotations");
        assert_eq!(ann_file.bookmarks.len(), 2);
    }
}
