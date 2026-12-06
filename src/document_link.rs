use enzui_iced_core::portal::open_uri::OpenUri;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DocumentLink {
    PdfPage(usize),
    EpubAnchor { chapter: usize, offset: usize },
    External(OpenUri),
}

pub(crate) fn external_uri(target: &str) -> Option<OpenUri> {
    let (scheme, address) = target.split_once(':')?;
    if target.len() > 8192 || address.is_empty() {
        return None;
    }
    ["http", "https", "mailto"]
        .iter()
        .any(|allowed| scheme.eq_ignore_ascii_case(allowed))
        .then(|| OpenUri::parse(target).ok())
        .flatten()
}

pub(crate) const OPEN_LINK_ERROR: &str = "The desktop could not open the link.";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_web_and_mail_schemes_can_reach_the_portal() {
        for uri in [
            "http://example.invalid/",
            "HTTPS://example.invalid/",
            "mailto:reader@example.invalid",
        ] {
            assert_eq!(external_uri(uri).unwrap().as_str(), uri);
        }
        for uri in [
            "file:///etc/passwd",
            "JaVaScRiPt:alert(1)",
            "data:text/plain,foo",
            "//example.invalid/",
            " https://example.invalid/",
            "https:",
        ] {
            assert!(external_uri(uri).is_none());
        }
    }
}
