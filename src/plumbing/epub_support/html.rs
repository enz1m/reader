//! Footnote stripping and HTML-to-text.

/// Strip footnote/endnote body elements from HTML so they don't appear in
/// the reading flow's plain text.  Removes `<aside>`, `<div>`, `<section>`,
/// `<p>`, and `<li>` elements whose `epub:type`, `role`, or `class` marks
/// them as footnote/endnote bodies.  Ref *anchors* (`<a>`) are kept so the
/// label text ("1", "†") remains in the prose for `locate_footnote_refs`.
pub fn strip_footnote_bodies(html: &str) -> String {
    // ASCII case folding preserves the byte positions of the original UTF-8.
    let lower = html.to_ascii_lowercase();
    let tags = [
        ("<aside", "</aside>"),
        ("<div", "</div>"),
        ("<section", "</section>"),
        ("<p", "</p>"),
        ("<li", "</li>"),
    ];
    let note_markers = [
        "footnote",
        "endnote",
        "note",
        "rearnote",
        "doc-footnote",
        "doc-endnote",
        "doc-note",
    ];
    let mut out = String::with_capacity(html.len());
    let mut kept_from = 0;
    let mut scan = 0;

    while let Some(offset) = lower[scan..].find('<') {
        let start = scan + offset;
        scan = start + 1;
        let removed_to = tags.iter().find_map(|&(open, close)| {
            let tail = lower[start..].strip_prefix(open)?;
            if !matches!(
                tail.as_bytes().first(),
                Some(b' ' | b'>' | b'\n' | b'\r' | b'\t')
            ) {
                return None;
            }
            let tag_end = tail.find('>')?;
            if !note_markers
                .iter()
                .any(|marker| tail[..tag_end].contains(marker))
            {
                return None;
            }
            let close_start = tail[tag_end..].find(close)?;
            Some(start + open.len() + tag_end + close_start + close.len())
        });
        if let Some(end) = removed_to {
            out.push_str(&html[kept_from..start]);
            kept_from = end;
            scan = end;
        }
    }
    out.push_str(&html[kept_from..]);
    out
}

#[derive(Default)]
pub(super) struct ReadingHtml {
    pub text: String,
    pub links: Vec<(std::ops::Range<usize>, String)>,
    pub anchors: std::collections::HashMap<String, usize>,
}

/// Strip HTML tags and return plain text content.
pub fn html_to_plain_text(html: &str) -> String {
    project_html(html, false).text
}

pub(super) fn project_html(html: &str, retain_links: bool) -> ReadingHtml {
    use quick_xml::events::BytesStart;
    const MAX_LINKS: usize = 2048;
    const MAX_ID_BYTES: usize = 8192;
    let mut links = Vec::new();
    let mut anchors = std::collections::HashMap::new();
    let mut active_link: Option<(usize, String)> = None;
    let mut tag_start = 0;
    let mut tag_quote = None;
    let mut result = String::with_capacity(html.len());
    let mut char_count = 0usize;
    let mut in_tag = false;
    let mut in_style = false;
    let mut in_script = false;
    let mut last_was_space = true;

    let chars: Vec<char> = html.chars().collect();
    let len = chars.len();
    let mut i = 0;

    while i < len {
        if !in_tag && chars[i] == '<' {
            in_tag = true;
            tag_start = i + 1;
            // Check for block elements that need newlines
            let rest_end = std::cmp::min(i + 20, len);
            let rest: String = chars[i..rest_end].iter().collect();
            let rest_lower = rest.to_lowercase();
            if (rest_lower.starts_with("<br")
                || rest_lower.starts_with("<p")
                || rest_lower.starts_with("<div")
                || rest_lower.starts_with("<h1")
                || rest_lower.starts_with("<h2")
                || rest_lower.starts_with("<h3")
                || rest_lower.starts_with("<h4")
                || rest_lower.starts_with("<h5")
                || rest_lower.starts_with("<h6")
                || rest_lower.starts_with("<li")
                || rest_lower.starts_with("<tr"))
                && !result.is_empty()
                && !result.ends_with('\n')
            {
                result.push('\n');
                char_count += 1;
                last_was_space = true;
            }
            if rest_lower.starts_with("<style") {
                in_style = true;
            }
            if rest_lower.starts_with("<script") {
                in_script = true;
            }
            i += 1;
            continue;
        }

        if in_tag {
            match (tag_quote, chars[i]) {
                (Some(quote), ch) if ch == quote => tag_quote = None,
                (None, ch @ ('"' | '\'')) => tag_quote = Some(ch),
                _ => {}
            }
        }
        if in_tag && tag_quote.is_none() && chars[i] == '>' {
            in_tag = false;
            if retain_links && !in_style && !in_script {
                let tag: String = chars[tag_start..i].iter().collect();
                let name = tag
                    .split_once(char::is_whitespace)
                    .map_or(tag.as_str(), |(name, _)| name);
                let element = BytesStart::from_content(tag.as_str(), name.len());
                let attr = |key: &[u8]| {
                    let attr = element
                        .html_attributes()
                        .filter_map(Result::ok)
                        .find(|attribute| attribute.key.as_ref().eq_ignore_ascii_case(key))?;
                    let value =
                        quick_xml::escape::unescape(std::str::from_utf8(&attr.value).ok()?).ok()?;
                    (!value.is_empty() && value.len() <= MAX_ID_BYTES).then(|| value.into_owned())
                };
                if name.eq_ignore_ascii_case("/a") || name.eq_ignore_ascii_case("a") {
                    if let Some((start, href)) = active_link.take()
                        && start < char_count
                        && links.len() < MAX_LINKS
                    {
                        links.push((start..char_count, href));
                    }
                    if name.eq_ignore_ascii_case("a")
                        && links.len() < MAX_LINKS
                        && let Some(href) = attr(b"href")
                    {
                        active_link = Some((char_count, href));
                    }
                }
                if !name.starts_with('/') && anchors.len() < MAX_LINKS {
                    let id = attr(b"id").or_else(|| {
                        name.eq_ignore_ascii_case("a")
                            .then(|| attr(b"name"))
                            .flatten()
                    });
                    if let Some(id) = id {
                        anchors.entry(id).or_insert(char_count);
                    }
                }
            }
            // Check for closing style/script
            let back_start = i.saturating_sub(8);
            let back: String = chars[back_start..=i].iter().collect();
            let back_lower = back.to_lowercase();
            if back_lower.contains("/style>") {
                in_style = false;
            }
            if back_lower.contains("/script>") {
                in_script = false;
            }
            i += 1;
            continue;
        }

        if !in_tag && !in_style && !in_script {
            let ch = chars[i];
            if ch == '&' {
                let rest_end = std::cmp::min(i + 10, len);
                let rest: String = chars[i..rest_end].iter().collect();
                let previous_len = result.len();
                if rest.starts_with("&amp;") {
                    result.push('&');
                    i += 5;
                } else if rest.starts_with("&lt;") {
                    result.push('<');
                    i += 4;
                } else if rest.starts_with("&gt;") {
                    result.push('>');
                    i += 4;
                } else if rest.starts_with("&nbsp;") {
                    result.push(' ');
                    i += 6;
                } else if rest.starts_with("&quot;") {
                    result.push('"');
                    i += 6;
                } else if rest.starts_with("&#") {
                    if let Some(semi) = rest.find(';') {
                        let num_str = &rest[2..semi];
                        if let Ok(code) = if num_str.starts_with('x') || num_str.starts_with('X') {
                            u32::from_str_radix(&num_str[1..], 16)
                        } else {
                            num_str.parse::<u32>()
                        } && let Some(c) = char::from_u32(code)
                        {
                            result.push(c);
                        }
                        i += semi + 1;
                    } else {
                        result.push('&');
                        i += 1;
                    }
                } else {
                    result.push('&');
                    i += 1;
                }
                char_count += usize::from(result.len() > previous_len);
                last_was_space = false;
                continue;
            } else if ch.is_whitespace() {
                if !last_was_space {
                    result.push(' ');
                    char_count += 1;
                    last_was_space = true;
                }
            } else {
                result.push(ch);
                char_count += 1;
                last_was_space = false;
            }
        }
        i += 1;
    }

    if let Some((start, href)) = active_link
        && start < char_count
        && links.len() < MAX_LINKS
    {
        links.push((start..char_count, href));
    }
    let text = result.trim();
    let leading = result[..result.len() - result.trim_start().len()]
        .chars()
        .count();
    if leading > 0 {
        for (range, _) in &mut links {
            *range = range.start.saturating_sub(leading)..range.end.saturating_sub(leading);
        }
        for offset in anchors.values_mut() {
            *offset = offset.saturating_sub(leading);
        }
    }
    ReadingHtml {
        text: text.to_owned(),
        links,
        anchors,
    }
}

#[cfg(test)]
mod tests {
    use super::strip_footnote_bodies;

    #[test]
    fn strips_mixed_case_note_bodies_without_changing_surrounding_utf8() {
        let html = concat!(
            "<p>İstanbul <a href='#fn'>†漢</a> 🌿</p>",
            "<AsIdE\tclass='DOC-FOOTNOTE' id='fn'>Do not read this inline.</aSiDe>",
            "<section\u{a0}class='note'>Not an ASCII tag delimiter.</section>",
            "<P\nrole='DOC-ENDNOTE'>Another note.</P>",
            "<li class='note'>A note body with no closing tag.",
        );
        assert_eq!(
            strip_footnote_bodies(html),
            concat!(
                "<p>İstanbul <a href='#fn'>†漢</a> 🌿</p>",
                "<section\u{a0}class='note'>Not an ASCII tag delimiter.</section>",
                "<li class='note'>A note body with no closing tag.",
            ),
        );
    }
}
