//! The files of the articles as the proposal lists them (ZAM-053, ZAM-054, EXT-101): the decision half of what the add-on did
//! before the move. A file is a **request** that the host runs into its spool when the file's section is new or changed (so an
//! unchanged article downloads nothing); a file over the account's cap is a `too_big` entry with the address of the ticket;
//! a small inline picture is marked so that the host does not keep a signature logo that an earlier section brought. The host
//! writes the files (name, folder, media dedup) and links them; the add-on never sees a byte of them.

use crate::client::{Article, Attachment, Client};
use crate::names::portable_name;
use crate::note::{cut, file_name_of, one_line, ArticleFiles};
use shale_source_protocol::{FileRequest, TooBigFile};

/// An inline image under this size whose bytes were seen before in the ticket is a repeated logo (ZAM-054).
pub const LOGO_MAX: u64 = 10_000;

/// Whether the attachment is a picture (by its type, or by its name's ending).
pub fn is_image(a: &Attachment) -> bool {
    let ext = a.filename.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    a.mime.starts_with("image/") || matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "svg")
}

/// The key of a file in its proposal, which a `{{file:<key>}}` names: unique over the whole ticket.
pub fn file_key(article: u64, attachment: u64) -> String {
    format!("{article}-{attachment}")
}

/// The end of the download path that an inline picture's `src` ends in (EXT-100): the host compares it without the query.
pub fn url_tail(ticket: u64, article: u64, attachment: u64) -> String {
    format!("/ticket_attachment/{ticket}/{article}/{attachment}")
}

/// A file name that works on every system and holds no path.
fn safe_name(name: &str) -> String {
    let n = portable_name(name.trim(), 90);
    if n.is_empty() {
        "file".into()
    } else {
        n
    }
}

/// The name of the file as the host saves it: `<article>-<attachment>-<name>` (link-safe), as before the move, so that the files of
/// an existing note keep matching (ZAM-053).
pub fn file_name(article: u64, a: &Attachment) -> String {
    let name = if a.filename.trim().is_empty() { format!("file-{}", a.id) } else { a.filename.trim().to_string() };
    format!("{article}-{}-{}", a.id, safe_name(&name))
}

/// The files of one article: requests, and the entries of the files over the cap (`max_bytes`, ZAM-053).
pub fn files(client: &Client, ticket: u64, article: &Article, max_bytes: u64, ticket_url: &str) -> ArticleFiles {
    let mut out = ArticleFiles::default();
    let section = article.id.to_string();
    for a in &article.attachments {
        // (a name is cut to what a line of the proposal may hold; Zammad's own are far shorter)
        let shown = cut(&one_line(&file_name_of(a)), 250).to_string();
        let shown = if shown.is_empty() { format!("file-{}", a.id) } else { shown };
        let key = file_key(article.id, a.id);
        if a.size > max_bytes {
            out.too_big.push(TooBigFile { key, section: section.clone(), name: shown, size: a.size, url: ticket_url.to_string() });
            continue;
        }
        out.files.push(FileRequest {
            key,
            section: section.clone(),
            name: file_name(article.id, a),
            display: Some(shown.clone()),
            picture: is_image(a),
            content_id: (!a.content_id.is_empty()).then(|| cut(&one_line(&a.content_id), 500).to_string()),
            url_tail: Some(url_tail(ticket, article.id, a.id)),
            size: Some(a.size),
            // a small inline picture that an earlier section of the ticket had is a repeated signature logo (ZAM-054)
            skip_repeat_below: (a.inline && is_image(a)).then_some(LOGO_MAX),
            request: client.attachment_request(ticket, article.id, a.id),
        });
    }
    out
}

#[cfg(test)]
#[path = "attachments_tests.rs"]
mod tests;
