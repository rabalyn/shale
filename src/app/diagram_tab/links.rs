//! What a click on a link of a diagram does (EXT-361, EXT-383). The text of a link is the add-on's and so untrusted: it is sorted into four kinds and nothing else, and a
//! kind that is not understood is refused with a reason that the person reads. A web or mail address goes to Shale's own opener, which checks it again (`opener::check_url`,
//! SEC-036, the same rules as a link in a note); a name or path of the vault goes to the link opener of the note, never as a path of the file system, so the add-on cannot name a file
//! outside the vault (no absolute path, no drive, no `..`, no backslash); `data:page/id,<id>` is another page of the same diagram.

use crate::i18n::tr;

/// The longest link that is looked at, in characters.
const MAX_LINK_CHARS: usize = 2048;

/// The longest page id of a page link, in characters.
const MAX_PAGE_ID_CHARS: usize = 256;

/// What a link is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Link {
    /// `data:page/id,<id>`: another page of the same diagram (the id as written).
    Page(String),
    /// A web or mail address (the opener checks it before it opens anything).
    Url(String),
    /// A note or file of the vault by name or relative path, with a heading when the link has one.
    Note { target: String, heading: Option<String> },
    /// Not opened; the reason, in the words of the window's language.
    Refused(String),
}

/// Whether `text` begins with a URL scheme (`https:`, `mailto:`, `file:`, `javascript:`) and so is no name of the vault; a single letter and a colon is a drive.
fn has_scheme(text: &str) -> bool {
    let Some((scheme, _)) = text.split_once(':') else { return false };
    scheme.chars().next().is_some_and(|c| c.is_ascii_alphabetic()) && scheme.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '.' | '-'))
}

/// The page id of a `data:page/id,<id>` link, when it is one (the prefix in any case).
fn page_id(text: &str) -> Option<&str> {
    const PREFIX: &str = "data:page/id,";
    text.get(..PREFIX.len()).filter(|p| p.eq_ignore_ascii_case(PREFIX)).map(|_| &text[PREFIX.len()..])
}

/// A link of the vault: not absolute, no drive, no backslash, no `..` part.
fn vault_path_ok(target: &str) -> bool {
    !target.is_empty() && !target.starts_with(['/', '\\']) && !target.contains(['\\', ':']) && !target.split('/').any(|part| part == "..")
}

/// Sorts the link of an item.
pub(super) fn classify(link: &str) -> Link {
    let text = link.trim();
    if text.is_empty() || text.chars().count() > MAX_LINK_CHARS || text.chars().any(char::is_control) {
        return Link::Refused(tr("diagram-link-bad"));
    }
    if let Some(id) = page_id(text) {
        let plain = !id.is_empty() && id.chars().count() <= MAX_PAGE_ID_CHARS;
        return if plain { Link::Page(id.to_string()) } else { Link::Refused(tr("diagram-link-page-id")) };
    }
    if has_scheme(text) || text.to_ascii_lowercase().starts_with("www.") {
        // (the opener's own words are English: the sentence here is the window's)
        return match crate::opener::check_url(text) {
            Ok(url) => Link::Url(url),
            Err(_) => Link::Refused(tr("diagram-link-address")),
        };
    }
    let (target, heading) = match text.split_once('#') {
        Some((target, heading)) => (target, Some(heading.trim().to_string()).filter(|h| !h.is_empty())),
        None => (text, None),
    };
    if vault_path_ok(target) {
        Link::Note { target: target.to_string(), heading }
    } else {
        Link::Refused(tr("diagram-link-scope"))
    }
}
