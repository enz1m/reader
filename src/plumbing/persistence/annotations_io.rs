//! Annotation open, load, and save.

use super::annotations_fs::{
    compatibility_data_resolver, try_annotation_store_at, unavailable_annotation_store,
};
use super::book_records::{BookIdentity, BookRecords};
use super::state::authority_outcome;
use super::*;
#[cfg(test)]
use super::{annotations_fs::annotations_path_with_authorities, state_support::publish_raw};

// Resolve the parent once while it is reachable. StateAuthority then retains
// that directory by descriptor even if the selected alias is renamed later.
fn retained_publication_path(destination: &Path) -> Result<PathBuf, String> {
    let parent = destination
        .parent()
        .ok_or_else(|| "annotation destination has no parent".to_string())?;
    let name = destination
        .file_name()
        .ok_or_else(|| "annotation destination has no file name".to_string())?;
    parent
        .canonicalize()
        .map(|parent| parent.join(name))
        .map_err(|error| error.to_string())
}

pub(crate) fn open_annotations_authority_with_data(
    source_path: &str,
    resolver: &XdgResolver,
    data_resolver: &AppDataResolver,
    annotations_root: Option<&Path>,
) -> OpenedAnnotations {
    let book = BookIdentity::read(source_path);
    let opened = BookRecords::read(data_resolver, annotations_root).and_then(|records| {
        let destination = records.destination(&book);
        let publication_path = retained_publication_path(&destination)?;
        let store = try_annotation_store_at(publication_path.clone(), source_path)?;
        Ok((records, destination, publication_path, store))
    });
    let Ok((records, destination, publication_path, store)) = opened else {
        return OpenedAnnotations {
            destination: None,
            store: unavailable_annotation_store(),
            load: AuthorityLoad::Unavailable(empty_annotations(source_path)),
            unsaved: false,
        };
    };
    let origin = StateOrigin::Annotations {
        source_path: source_path.to_string(),
    };
    let loaded = store.load();
    let retained_read = store.take_retained_read();
    let mut load = authority_outcome(
        loaded,
        origin,
        publication_path,
        resolver,
        retained_read.as_deref(),
    );
    let mut unsaved = false;
    match &mut load {
        AuthorityLoad::Missing(file) => {
            initialise_annotation_fallback(file, source_path);
            unsaved = records.complete(source_path, &book, file);
        }
        AuthorityLoad::Loaded(file) => unsaved = records.complete(source_path, &book, file),
        AuthorityLoad::Unavailable(file) | AuthorityLoad::Recovery { fallback: file, .. } => {
            initialise_annotation_fallback(file, source_path);
        }
    }
    OpenedAnnotations {
        destination: Some(destination),
        store,
        load,
        unsaved,
    }
}

/// Opens one annotation authority and retains its exact destination.
pub fn open_annotations_authority(
    source_path: &str,
    resolver: &XdgResolver,
    annotations_root: Option<&Path>,
) -> OpenedAnnotations {
    open_annotations_authority_with_data(
        source_path,
        resolver,
        &compatibility_data_resolver(resolver),
        annotations_root,
    )
}

pub(crate) fn load_annotations_authority_with_data(
    source_path: &str,
    resolver: &XdgResolver,
    data_resolver: &AppDataResolver,
    annotations_root: Option<&Path>,
) -> (AnnotationStore, AuthorityLoad<AnnotationsFile>) {
    let opened = open_annotations_authority_with_data(
        source_path,
        resolver,
        data_resolver,
        annotations_root,
    );
    (opened.store, opened.load)
}

pub fn load_annotations_authority_with_roots(
    source_path: &str,
    resolver: &XdgResolver,
    annotations_root: Option<&Path>,
) -> (AnnotationStore, AuthorityLoad<AnnotationsFile>) {
    load_annotations_authority_with_data(
        source_path,
        resolver,
        &compatibility_data_resolver(resolver),
        annotations_root,
    )
}

pub(crate) fn recovery_worker_failure_with_data(
    origin: StateOrigin,
    _resolver: &XdgResolver,
    _data_resolver: &AppDataResolver,
    _annotations_root: Option<&Path>,
) -> RecoveryReload {
    match origin {
        StateOrigin::Library => RecoveryReload::Library {
            store: unavailable_app_state_store(),
            outcome: AuthorityLoad::Unavailable(empty_app_state()),
        },
        StateOrigin::Annotations { source_path } => RecoveryReload::Annotations {
            source_key: canonical_key(&source_path),
            destination: None,
            source_path: source_path.clone(),
            store: unavailable_annotation_store(),
            outcome: AuthorityLoad::Unavailable(empty_annotations(&source_path)),
            unsaved: false,
        },
    }
}

pub(crate) fn reload_recovery_with_data(
    origin: StateOrigin,
    resolver: &XdgResolver,
    data_resolver: &AppDataResolver,
    annotations_root: Option<&Path>,
) -> RecoveryReload {
    match origin {
        StateOrigin::Library => {
            let (store, outcome) = load_state_authority(resolver);
            RecoveryReload::Library { store, outcome }
        }
        StateOrigin::Annotations { source_path } => {
            let opened = open_annotations_authority_with_data(
                &source_path,
                resolver,
                data_resolver,
                annotations_root,
            );
            RecoveryReload::Annotations {
                source_key: canonical_key(&source_path),
                destination: opened.destination,
                source_path,
                store: opened.store,
                outcome: opened.load,
                unsaved: opened.unsaved,
            }
        }
    }
}

pub fn reload_recovery(
    origin: StateOrigin,
    resolver: &XdgResolver,
    annotations_root: Option<&Path>,
) -> RecoveryReload {
    reload_recovery_with_data(
        origin,
        resolver,
        &compatibility_data_resolver(resolver),
        annotations_root,
    )
}

pub fn annotation_bookmark_count_with_roots(
    source_path: &str,
    resolver: &XdgResolver,
    annotations_root: Option<&Path>,
) -> Option<usize> {
    BookRecords::read(&compatibility_data_resolver(resolver), annotations_root)
        .ok()?
        .bookmark_count(source_path)
}

pub(crate) fn initialise_annotation_fallback(file: &mut AnnotationsFile, source_path: &str) {
    file.version = default_version();
    file.source_path = source_path.to_string();
    file.next_id = 1;
}

/// Compatibility loader returning a fallback without exposing recovery authority.
/// Load failures may still preserve a recovery copy; document startup uses
/// [`load_annotations_authority_with_roots`] to retain write protection.
pub fn load_annotations_with_roots(
    source_path: &str,
    resolver: &XdgResolver,
    annotations_root: Option<&Path>,
) -> AnnotationsFile {
    load_annotations_authority_with_roots(source_path, resolver, annotations_root)
        .1
        .into_parts()
        .0
}

pub fn load_annotations_with_resolver(
    source_path: &str,
    resolver: &XdgResolver,
) -> AnnotationsFile {
    load_annotations_with_roots(source_path, resolver, None)
}

pub fn load_annotations(source_path: &str) -> AnnotationsFile {
    let annotations_root = std::env::var_os(ANNOTATIONS_DIR_ENV).map(PathBuf::from);
    load_annotations_with_roots(
        source_path,
        &XdgResolver::from_env(),
        annotations_root.as_deref(),
    )
}

#[cfg(test)]
pub(crate) fn serialize_annotations_pretty(file: &AnnotationsFile) -> Result<String, String> {
    record_serialization();
    bounded_json::validate_annotations(file)?;
    let body = serde_json::to_string_pretty(file)
        .map_err(|error| format!("Cannot serialise annotations: {error}"))?;
    if u64::try_from(body.len()).unwrap_or(u64::MAX) > bounded_json::MAX_ANNOTATION_JSON_BYTES {
        return Err("serialized annotations exceed the byte limit".into());
    }
    Ok(body)
}

#[cfg(test)]
pub(crate) fn write_serialized_annotations_with_roots(
    source_path: &str,
    serialized: &str,
    resolver: &XdgResolver,
    annotations_root: Option<&Path>,
) -> Result<(), String> {
    if u64::try_from(serialized.len()).unwrap_or(u64::MAX) > bounded_json::MAX_ANNOTATION_JSON_BYTES
    {
        return Err("serialized annotations exceed the byte limit".into());
    }
    let path = annotations_path_with_authorities(
        source_path,
        &compatibility_data_resolver(resolver),
        annotations_root,
    )?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("Cannot create annotations dir: {e}"))?;
    }
    publish_raw(&path, serialized.as_bytes()).map_err(|e| format!("Cannot write annotations: {e}"))
}

/// Persist a document's annotations using an explicit resolver.
pub fn save_annotations_with_roots(
    source_path: &str,
    file: &AnnotationsFile,
    resolver: &XdgResolver,
    annotations_root: Option<&Path>,
) -> Result<(), String> {
    let (store, outcome) =
        load_annotations_authority_with_roots(source_path, resolver, annotations_root);
    if !matches!(
        outcome,
        AuthorityLoad::Missing(_) | AuthorityLoad::Loaded(_)
    ) {
        return Err("Reader annotation replacement is not authorized".into());
    }
    store
        .save_blocking(file)
        .map_err(|error| format!("Cannot write annotations: {error}"))
}

pub fn save_annotations_with_resolver(
    source_path: &str,
    file: &AnnotationsFile,
    resolver: &XdgResolver,
) -> Result<(), String> {
    save_annotations_with_roots(source_path, file, resolver, None)
}

/// Persist a document's annotations using the current production environment.
pub fn save_annotations(source_path: &str, file: &AnnotationsFile) -> Result<(), String> {
    let annotations_root = std::env::var_os(ANNOTATIONS_DIR_ENV).map(PathBuf::from);
    save_annotations_with_roots(
        source_path,
        file,
        &XdgResolver::from_env(),
        annotations_root.as_deref(),
    )
}

pub fn add_annotation(
    file: &mut AnnotationsFile,
    page: usize,
    kind: &str,
    text: &str,
    color: &str,
) -> u64 {
    add_annotation_with_position(file, page, kind, text, color, AnnotationPosition::None)
}

/// Full form: also stamps a typed position on the new annotation.
/// Prefer this at every callsite where the position is known — plain
/// `add_annotation` remains for chapter/page-level notes without a rect.
pub fn add_annotation_with_position(
    file: &mut AnnotationsFile,
    page: usize,
    kind: &str,
    text: &str,
    color: &str,
    position: AnnotationPosition,
) -> u64 {
    add_annotation_full(file, page, kind, text, color, position, "", "")
}

/// Full form: also stamps a style + optional sticky-note body.
/// - `style` accepts `"highlight"` (filled rect) | `"underline"` |
///   `"strikethrough"` | `"squiggly"`. Empty defaults to `"highlight"` for
///   annotations of kind `"highlight"`, and to `""` for kind `"note"`.
/// - `note` is a sticky-note body attached to a highlight; empty means the
///   annotation is just a coloured highlight (or, for `kind == "note"`, the
///   note text lives in `text`).
#[allow(clippy::too_many_arguments)]
pub fn add_annotation_full(
    file: &mut AnnotationsFile,
    page: usize,
    kind: &str,
    text: &str,
    color: &str,
    position: AnnotationPosition,
    style: &str,
    note: &str,
) -> u64 {
    let id = file.next_id.max(1);
    file.next_id = id + 1;
    let style = if style.is_empty() && kind == "highlight" {
        "highlight".to_string()
    } else {
        style.to_string()
    };
    file.annotations.push(Annotation {
        id,
        page,
        kind: kind.to_string(),
        text: text.to_string(),
        color: color.to_string(),
        created: current_timestamp(),
        position: position.to_stored(),
        style,
        note: note.to_string(),
        pdf_binding: None,
        quads: Vec::new(),
    });
    id
}
