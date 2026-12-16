//! A private comment that an earlier push sent (XWIKI-190, #1460): Shale 0.9.0 sent the comments of a note (`%%…%%`, `<!-- … -->`) as visible page text. The host
//! sends none now, and this module tells the person which pages still hold one: the add-on is asked about each page anyway, so the text on the server is at hand
//! (`Remote.content`). A page whose server text shows a comment that the text to send does not have gets one line with the note's key, in a dry run too, and the line never
//! holds a word of the comment.
//!
//! The writer escapes plain text (`writer::escape`): `%` is no mark, so `%%x%%` is on the page as it was written; the pair `--` of `<!-- x -->` is written `~-~-`, so the
//! comment is `<!~-~- x ~-~->` (the `>` has a `~` before it at the start of a line). What is in `{{code}}…{{/code}}`, `{{{…}}}` or `##…##` is code or verbatim and no comment.

use crate::client::Remote;
use crate::push::{Decision, Stored};

/// The text without its code and verbatim parts (each is one space): a `%%` in code is no comment.
fn without_code(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while !rest.is_empty() {
        let next = [("{{code", "{{/code}}"), ("{{{", "}}}"), ("##", "##")].into_iter().filter_map(|(open, close)| rest.find(open).map(|at| (at, open, close))).min_by_key(|m| m.0);
        let Some((at, open, close)) = next else {
            out.push_str(rest);
            break;
        };
        out.push_str(&rest[..at]);
        let after = &rest[at + open.len()..];
        // a part that is never closed runs to the end of the text, where nothing is said (never a warning that may be wrong)
        let Some(end) = after.find(close) else { break };
        out.push(' ');
        rest = &after[end + close.len()..];
    }
    out
}

/// How many comments `text` shows: for each of `shapes` (opener, closer) the text from an opener to the next closer, over lines too; a sign that is never closed is no comment (as
/// for `find`). `tilde` says that the closer of the shape may be followed by the `~` the writer puts before a `>` at the start of a line.
fn count(text: &str, shapes: &[(&str, &str)], tilde: bool) -> usize {
    let mut rest = text;
    let mut n = 0;
    loop {
        let next = shapes.iter().filter_map(|(open, close)| rest.find(open).map(|at| (at, open, close))).min_by_key(|m| m.0);
        let Some((at, open, close)) = next else { return n };
        let after = &rest[at + open.len()..];
        let Some(end) = after.find(close) else { return n };
        let tail = &after[end + close.len()..];
        rest = if tilde { tail.strip_prefix('~').unwrap_or(tail) } else { tail };
        n += 1;
    }
}

/// How many comments the page shows, as the writer wrote them: in the text `%%` … `%%` and `<!~-~-` … `~-~->` (the `--` pair is escaped, a `>` at the start of a line too), and
/// in the title, which the writer takes as it is, `%%` … `%%` and `<!--` … `-->`.
fn comments_in(title: Option<&str>, content: Option<&str>) -> usize {
    let body = content.map_or(0, |c| count(&without_code(c), &[("%%", "%%"), ("<!~-~-", "~-~-")], true));
    body + title.map_or(0, |t| count(t, &[("%%", "%%"), ("<!--", "-->")], false))
}

/// The line for the page of note `key` when the server's title or text holds a comment that `ours` (the title and the text to send) does not, and Shale made the page
/// (`stored`: a page that is not Shale's is a colleague's, and a `%%` there says nothing about us), or none. `decision` says what happens to the page: an update takes the
/// comment off the page (a dry run: would), a refused page may have been changed since, so its text is said to *look like* a comment. The comment itself is never in the line.
pub fn warning(key: &str, stored: Option<&Stored>, remote: Option<&Remote>, ours: (&str, &str), decision: &Decision, dry_run: bool) -> Option<String> {
    let (remote, _) = remote.zip(stored)?;
    if comments_in(remote.title.as_deref(), remote.content.as_deref()) <= comments_in(Some(ours.0), Some(ours.1)) {
        return None;
    }
    match decision {
        Decision::Update => {
            let takes = if dry_run { "this push would take it off the page" } else { "this push takes it off the page" };
            Some(format!("{key}: a private comment was sent before: {takes}, but the XWiki keeps it in the history of the page"))
        }
        Decision::Refuse(_) => {
            Some(format!("{key}: its page still shows text that looks like a private comment; if an earlier push sent it, it is still on the page, which is not updated, and the XWiki keeps it in the history of the page"))
        }
        Decision::Create | Decision::Same | Decision::TakeOver(_) => None,
    }
}
