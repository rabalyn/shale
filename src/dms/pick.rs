//! What a picked document does (DMS-037, DMS-039, DMS-040, DMS-042): link or download, the Paperless link that stands for the
//! document until its file has arrived, and the text that replaces it. Pure text work, tested without a window.

use super::settings::Pick;

/// The `paperless:` key of the front matter of a note (`link` or `download`), when it has one (DMS-039).
pub fn front_matter_pick(note: &str) -> Option<Pick> {
    let rest = note.strip_prefix("---\n").or_else(|| note.strip_prefix("---\r\n"))?;
    for line in rest.lines() {
        if line.trim_end() == "---" || line.trim_end() == "..." {
            break;
        }
        if let Some(v) = line.strip_prefix("paperless:") {
            return match v.trim().trim_matches(['"', '\'']).to_ascii_lowercase().as_str() {
                "link" => Some(Pick::Link),
                "download" => Some(Pick::Download),
                _ => None,
            };
        }
    }
    None
}

/// What a pick does: the note's key over the vault's default, and `flip` (Alt+Shift+L) for the other of the two (DMS-039).
pub fn effective(note: &str, default: Pick, flip: bool) -> Pick {
    let chosen = front_matter_pick(note).unwrap_or(default);
    match (chosen, flip) {
        (p, false) => p,
        (Pick::Link, true) => Pick::Download,
        (Pick::Download, true) => Pick::Link,
    }
}

/// The label of a link: the title without the characters that end a Markdown label, as one line (DMS-037); the same text the
/// completion writes (`completion::pick_text`), because the download finds its placeholder in the note by it.
fn label(title: &str, id: u64) -> String {
    let t: String = title.chars().filter(|c| !matches!(c, '[' | ']')).collect();
    let t = crate::remote_text::plain_name(&t);
    if t.is_empty() {
        format!("Document {id}")
    } else {
        t
    }
}

/// The address of a document's page: `<base>/documents/<id>/details` (DMS-037, DMS-057).
pub fn document_url(base: &str, id: u64) -> String {
    format!("{}/documents/{id}/details", base.trim_end_matches('/'))
}

/// The link to a document in Paperless: what a pick in link mode inserts, and what stands in the note while a download runs
/// (DMS-040): a link that works whether the file ever arrives or not.
pub fn link(base: &str, id: u64, title: &str) -> String {
    format!("[{}]({})", label(title, id), document_url(base, id))
}

/// What replaces the placeholder when the file has arrived (DMS-040, DMS-042): the link to the file in the vault and, next to it,
/// the source: the document in Paperless. `file_link` is the Markdown link to the vault file (`media::link_for`).
pub fn arrived(file_link: &str, base: &str, id: u64, title: &str) -> String {
    format!("{file_link} ([{} in Paperless]({}))", label(title, id), document_url(base, id))
}

#[cfg(test)]
#[path = "pick_tests.rs"]
mod tests;
