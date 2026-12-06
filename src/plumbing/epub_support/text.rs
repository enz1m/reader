//! EPUB text blocks, footnotes, and load types.

use super::*;

/// Represents an EPUB table-of-contents entry.
#[derive(Clone, Debug)]
pub struct EpubTocEntry {
    pub title: String,
    pub chapter_index: usize,
    pub level: usize,
}

/// Parsed EPUB metadata.
#[derive(Clone, Debug, Default)]
pub struct EpubMetadata {
    pub title: String,
    pub author: String,
    pub language: String,
    pub description: String,
    pub publisher: String,
}

/// Result of loading an EPUB file.
#[derive(Clone, Debug)]
pub struct EpubLoadResult {
    pub metadata: EpubMetadata,
    pub chapters: Vec<EpubChapter>,
    pub toc: Vec<EpubTocEntry>,
    /// All footnotes / endnotes found across the book, deduplicated per
    /// `(chapter, id)` and with labels resolved.  Empty when the book uses
    /// no notes.
    pub footnotes: Vec<Footnote>,
    /// Footnote reference sites per chapter — the in-text anchors that
    /// point at notes.  Used by the UI to render clickable inline markers
    /// in the chapter body.
    pub footnote_refs: Vec<FootnoteRef>,
    pub chapter_links: Vec<Vec<EpubLink>>,
}

#[derive(Clone, Debug)]
pub struct EpubLink {
    pub range: std::ops::Range<usize>,
    pub target: crate::document_link::DocumentLink,
}

impl EpubLoadResult {
    /// Resolve an inline reference from `source_chapter` to its parsed note body.
    ///
    /// Same-chapter identifiers are scoped to that chapter. Cross-chapter
    /// references additionally match their href, so repeated note ids in
    /// different XHTML resources cannot select the wrong body. Ambiguous,
    /// missing, and empty targets return `None`.
    pub fn resolve_footnote(&self, source_chapter: usize, target_id: &str) -> Option<&Footnote> {
        let mut matching_refs = self.footnote_refs.iter().filter(|reference| {
            reference.chapter == source_chapter && reference.target_id == target_id
        });
        let reference = matching_refs.next()?;
        if matching_refs.any(|candidate| candidate.target_href != reference.target_href) {
            return None;
        }

        let note = match reference.target_href.as_deref() {
            None => self
                .footnotes
                .iter()
                .find(|note| note.chapter == source_chapter && note.id == target_id),
            Some(href) => self
                .footnotes
                .iter()
                .find(|note| note.id == target_id && note.source_href.as_deref() == Some(href)),
        }?;
        (!note.text.trim().is_empty()).then_some(note)
    }
}

/// A highlight range for projection onto chapter text.
#[derive(Clone, Debug)]
pub struct EpubHighlightRange {
    pub chapter: usize,
    pub char_start: usize,
    pub char_end: usize,
    pub color: String,
    pub style: String,
}

/// A footnote-ref marker located in the chapter's plain text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocatedFootnoteRef {
    pub chapter: usize,
    /// Char offset in the chapter's `plain_text` where the label was found.
    pub char_pos: usize,
    /// Length in chars of the label in the plain text.
    pub char_len: usize,
    /// Target footnote id (e.g. "fn1").
    pub target_id: String,
    /// Display label ("1", "*", "†").
    pub label: String,
}

/// Locate footnote reference labels in a chapter's plain text.
///
/// For each `FootnoteRef` of `chapter_index`, scan forward through `plain_text` for its
/// label and accept the first unconsumed match.
///
/// Returns the located refs sorted by `char_pos` ascending.
pub fn locate_footnote_refs(
    plain_text: &str,
    chapter_index: usize,
    refs: &[FootnoteRef],
) -> Vec<LocatedFootnoteRef> {
    let chapter_refs: Vec<&FootnoteRef> =
        refs.iter().filter(|r| r.chapter == chapter_index).collect();
    if chapter_refs.is_empty() {
        return Vec::new();
    }

    let chars: Vec<char> = plain_text.chars().collect();
    let mut used_positions: Vec<bool> = vec![false; chars.len()];
    let mut results = Vec::new();

    for fref in &chapter_refs {
        let label = fref.label.trim();
        if label.is_empty() {
            continue;
        }
        let label_chars: Vec<char> = label.chars().collect();
        let label_len = label_chars.len();
        if label_len > chars.len() {
            continue;
        }
        // Short numeric labels prefer word-attached positions ("reference1") over
        // standalone ones ("Chapter 1"), avoiding heading and prose digits.
        let is_short_numeric = label_len <= 3 && label.bytes().all(|byte| byte.is_ascii_digit());
        let label_lower = label.to_lowercase();
        let mut best = None;
        for (pos, window) in chars.windows(label_len).enumerate() {
            if used_positions[pos] {
                continue;
            }
            if !is_short_numeric {
                if window.iter().collect::<String>().to_lowercase() == label_lower {
                    best = Some(pos);
                    break;
                }
                continue;
            }
            if window != label_chars {
                continue;
            }

            // A numeric label must span the entire number. Prefer a marker
            // attached to a word, retaining the first standalone match as fallback.
            let previous = pos.checked_sub(1).map(|index| chars[index]);
            let next = chars.get(pos + label_len);
            if previous.is_some_and(|c| c.is_ascii_digit())
                || next.is_some_and(char::is_ascii_digit)
            {
                continue;
            }
            if previous.is_some_and(char::is_alphabetic) {
                best = Some(pos);
                break;
            }
            best.get_or_insert(pos);
        }

        if let Some(pos) = best {
            used_positions[pos..pos + label_len].fill(true);
            results.push(LocatedFootnoteRef {
                chapter: chapter_index,
                char_pos: pos,
                char_len: label_len,
                target_id: fref.target_id.clone(),
                label: label.to_string(),
            });
        }
    }

    results.sort_by_key(|r| r.char_pos);
    results
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn footnote_labels_prefer_attached_numbers_and_keep_unicode_matching() {
        let source = "2 berth12 café2 deck2 ΟΣ";
        let refs = [
            ("first", "2"),
            ("second", "2"),
            ("fallback", "2"),
            ("greek", "ος"),
        ]
        .map(|(target_id, label)| FootnoteRef {
            chapter: 0,
            target_id: target_id.into(),
            target_href: None,
            label: label.into(),
        });
        let located = locate_footnote_refs(source, 0, &refs);
        let positions: Vec<_> = located
            .iter()
            .map(|r| (r.target_id.as_str(), r.char_pos))
            .collect();
        assert_eq!(
            positions,
            [
                ("fallback", 0),
                ("first", 14),
                ("second", 20),
                ("greek", 22)
            ]
        );
    }
}
