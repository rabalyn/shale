//! The one pass over a note's text before every export (EDIT-154, PDF-043, TEX-067, SITE-085,
//! DOCX-020, BOOK-023): the PDF, the LaTeX, the Word, the site and the book export each call
//! [`prepare_for_export`] first, at one place, and read what it returns.
//!
//! The steps run in a fixed order and keep every line where it was (error messages and thesis labels
//! count lines): the comments go first (so that nothing in a comment is flattened, numbered or
//! cited), then the block IDs `^id` (LINK-009), then a carousel is written out (PDF-040), then an inline
//! footnote `^[text]` becomes a reference with a definition at the end of the note (EDIT-167). A later step that gives the whole note a new
//! shape for an export (callouts, escapes, transclusion) is added here.

use std::borrow::Cow;

thread_local! {
    /// How many of the person's versions the exports of this thread left out since the count was last taken.
    static LEFT_OUT: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// The notes that were refused since the list was last taken: "name: line N has a marker without a partner".
    static REFUSED: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
    /// The notes whose versions of the person's were counted since the export began: a note that is embedded twice leaves its versions out once.
    static COUNTED: std::cell::RefCell<std::collections::BTreeSet<String>> = const { std::cell::RefCell::new(std::collections::BTreeSet::new()) };
    /// The notices about the notes read since the list was last taken (a comment that holds another `<!--`, an opener that is never closed, text held back, #1461; an embedded note that cannot be read, #1488).
    static COMMENT_NOTICES: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
    /// The notes whose comments were checked since the export began: a note that is read twice (embedded in two places) is said once.
    static CHECKED: std::cell::RefCell<std::collections::BTreeSet<String>> = const { std::cell::RefCell::new(std::collections::BTreeSet::new()) };
    /// The notices about footnote definitions that nothing uses, of the notes read since the list was last taken (EDIT-319). Only the exports that leave such a definition out take them.
    static FOOTNOTE_NOTICES: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
    /// The notes whose footnotes were checked since the export began: a note that is read twice (embedded in two places) is said once.
    static FOOTNOTES_CHECKED: std::cell::RefCell<std::collections::BTreeSet<String>> = const { std::cell::RefCell::new(std::collections::BTreeSet::new()) };
    /// Set while a text is read for something that is not the output (a title, an anchor, a property): nothing is counted or recorded then.
    static QUIET: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Run `f` without counting or recording what the pass leaves out: for a second reading of a note that the output reads once (the anchors of a chapter, its title).
pub fn quietly<R>(f: impl FnOnce() -> R) -> R {
    let before = QUIET.with(|q| q.replace(true));
    let out = f();
    QUIET.with(|q| q.set(before));
    out
}

/// The start of an export: what an earlier export, a preview or a push status left in the thread is gone, so that its count never reaches this one's message.
pub fn begin() {
    LEFT_OUT.with(|c| c.set(0));
    REFUSED.with(|r| r.borrow_mut().clear());
    COUNTED.with(|c| c.borrow_mut().clear());
    COMMENT_NOTICES.with(|c| c.borrow_mut().clear());
    CHECKED.with(|c| c.borrow_mut().clear());
    FOOTNOTE_NOTICES.with(|c| c.borrow_mut().clear());
    FOOTNOTES_CHECKED.with(|c| c.borrow_mut().clear());
}

/// Look at the comments of the note `name` before an export reads it (EDIT-154, #1461): the note's own text, so that the lines are those of its file (not those of the
/// text after embedded notes are written out or the front matter is taken off). What is doubtful is kept for [`take_comment_notices`], once for each note in an export. Nothing
/// is kept for a quiet reading, an empty name or a note without a `%%` or `<!--`. Never the text of a comment.
pub fn check_comments(text: &str, name: &str) {
    if name.is_empty() || QUIET.with(|q| q.get()) || (!text.contains("%%") && !text.contains("<!--")) {
        return;
    }
    if CHECKED.with(|c| c.borrow_mut().insert(name.to_string())) {
        let said = super::comments::notices(text, name);
        COMMENT_NOTICES.with(|c| c.borrow_mut().extend(said));
    }
}

/// Look at the footnote definitions of the note `name` before an export reads it (EDIT-319, #1472): a definition that no mark uses is not in a Word, LaTeX, Typst or website
/// export, and the export says so, with the note, the label and the line, never the words. The note's own stored text is read, as for [`check_comments`], so that the line is
/// that of the file: without the person's versions and the comments (the line is left out when the lines of the text are not those of the file any more). Once for a note in an
/// export, nothing for a quiet reading or an empty name. What is kept comes out through [`take_footnote_notices`]: the built-in PDF prints definitions where they stand and never takes it.
pub fn check_footnotes(text: &str, name: &str) {
    if name.is_empty() || QUIET.with(|q| q.get()) || !text.contains("]:") {
        return;
    }
    if FOOTNOTES_CHECKED.with(|c| c.borrow_mut().insert(name.to_string())) {
        let said = footnote_notices(text, name, &|_| false);
        FOOTNOTE_NOTICES.with(|c| c.borrow_mut().extend(said));
    }
}

/// The notices about the unused definitions of the text of a note, counting no mark at an offset for which `skip` is true (see [`super::footnote_unused::unused_where`]).
pub fn footnote_notices(text: &str, name: &str, skip: &dyn Fn(usize) -> bool) -> Vec<String> {
    let own = quietly(|| private_out(text, "").into_owned());
    let same_lines = own.matches('\n').count() == text.matches('\n').count();
    // (a mark in a comment uses nothing, and a definition in one is not written anyway; the lines stay)
    super::footnote_unused::unused_where(&super::comments::strip(&own), skip)
        .into_iter()
        .map(|u| {
            let at = if same_lines { format!(" (line {})", u.line + 1) } else { String::new() };
            format!("“{name}”: footnote “{}”{at} is not used and is left out", u.label)
        })
        .collect()
}

/// What [`check_footnotes`] kept since the last call, and the list starts again: for an export that leaves such a definition out to put into its warnings.
pub fn take_footnote_notices() -> Vec<String> {
    FOOTNOTE_NOTICES.with(|c| std::mem::take(&mut *c.borrow_mut()))
}

/// An export wrote other notes into the note `name` (embeds, query blocks): when the comments of the finished text are not empty, marks without a partner of two notes met
/// and the last strip takes the text between them out. Said once for a note, with its name, never with a line (the lines are those of several notes) or the text (#1461).
pub fn check_met(done: &str, name: &str) {
    if name.is_empty() || QUIET.with(|q| q.get()) || !(done.contains("%%") || done.contains("<!--")) {
        return;
    }
    if matches!(super::comments::strip(done), Cow::Owned(_)) && CHECKED.with(|c| c.borrow_mut().insert(format!("{name}\0met"))) {
        COMMENT_NOTICES.with(|c| c.borrow_mut().push(format!("“{name}”: marks of comments of two notes met when the notes were written together; the text between them is left out as a comment")));
    }
}

/// The step of the built-in PDF, LaTeX and Typst exports for raw HTML tags with an address (PDF-051, #1504): `text` as [`super::html_out::without_addresses`] leaves it, to be called
/// on the text after [`prepare_for_export`]. What it took out is said once for the note `name` (with the lines of it when `own`, the note's own text, has as many lines as
/// `text`: no embedded note was written into it), in the notices that [`take_comment_notices`] and [`notices`] give; never the address. Nothing is said for a quiet reading or an
/// empty name. The website and Word do not call it.
pub fn raw_html_out<'a>(text: &'a str, name: &str, own: &str) -> Cow<'a, str> {
    let done = super::html_out::without_addresses(text);
    if done.lines.is_empty() || name.is_empty() || QUIET.with(|q| q.get()) || !CHECKED.with(|c| c.borrow_mut().insert(format!("{name}\0html"))) {
        return done.text;
    }
    let lines: Vec<usize> = if text.matches('\n').count() == own.matches('\n').count() { done.lines.clone() } else { Vec::new() };
    COMMENT_NOTICES.with(|c| c.borrow_mut().push(raw_html_notice(name, done.lines.len(), &lines)));
    done.text
}

/// The notice of [`raw_html_out`]: how many tags, and the first lines where they stood.
fn raw_html_notice(name: &str, count: usize, lines: &[usize]) -> String {
    const NAMED: usize = 5;
    let mut lines = lines.to_vec();
    lines.dedup();
    let shown: Vec<String> = lines.iter().take(NAMED).map(usize::to_string).collect();
    let more = lines.len().saturating_sub(NAMED);
    let at = match (shown.len(), more) {
        (0, _) => String::new(),
        (1, 0) => format!(" (line {})", shown[0]),
        (_, 0) => format!(" (lines {})", shown.join(", ")),
        _ => format!(" (lines {} and more)", shown.join(", ")),
    };
    let what = if count == 1 {
        "1 HTML tag or link that cannot be printed (its address is not a web address, or it plays or loads a file) is".to_string()
    } else {
        format!("{count} HTML tags or links that cannot be printed (the address is not a web address, or the tag plays or loads a file) are")
    };
    format!("“{name}”: {what} left out{at}; the words stay")
}

/// What [`check_comments`] kept since the last call, and the list starts again: for an export to put into its warnings.
pub fn take_comment_notices() -> Vec<String> {
    COMMENT_NOTICES.with(|c| std::mem::take(&mut *c.borrow_mut()))
}

/// How many of the person's versions (blocks, OWN-009) the exports of this thread left out since the last call, and the count starts again. An export calls it after it has
/// read its notes and puts [`left_out_words`] into its warnings: the export never drops a person's version silently (OWN-020).
pub fn take_left_out() -> usize {
    LEFT_OUT.with(|c| c.replace(0))
}

/// The notes that were refused since the last call (a marker without a partner, OWN-020): none of their text was read. A single export ends with this as its error, a book or a
/// site leaves the note out and says so.
pub fn take_refused() -> Vec<String> {
    REFUSED.with(|r| std::mem::take(&mut *r.borrow_mut()))
}

/// The end of an export: what was left out of it is said in `warnings`, and a note whose markers of the person's versions do not pair ends it with the error (OWN-020).
pub fn finish(warnings: &mut Vec<String>) -> Result<(), String> {
    warnings.extend(take_comment_notices());
    warnings.extend(left_out_words(take_left_out(), "exported"));
    refused_as_error()
}

/// `Err` with the words of the refusals, when there are any ([`take_refused`]): for the exports of one note.
pub fn refused_as_error() -> Result<(), String> {
    let r = take_refused();
    if r.is_empty() {
        Ok(())
    } else {
        Err(r.join("; "))
    }
}

/// Whether a trimmed line is exactly a marker line of the PDF and thesis export (`<!-- shale: bibliography -->`, `list-of-figures`, `list-of-tables`, `list-of-abbreviations`,
/// `list-of-glossary`): the one HTML comment a sink's tree builder reads (and drops, with its warning), so the gate of the sinks leaves it as text (#1460). Here and not
/// in `sinks`, which may not use the PDF.
pub fn is_thesis_marker(trimmed: &str) -> bool {
    crate::pdf::blocks::Marker::of_line(trimmed).is_some()
}

/// What an export says of the versions it left out: "3 of your versions were not exported" (None for none).
pub fn left_out_words(n: usize, verb: &str) -> Option<String> {
    (n > 0).then(|| format!("{n} of your versions {} not {verb}", if n == 1 { "was" } else { "were" }))
}

/// A note's text as an export may read it, **before anything else reads it** (OWN-020): without the check line and without the person's versions, which are counted. A note with
/// a marker that has no partner is refused: its text is not read at all (the empty text), and [`take_refused`] names it. A note that has none of these is the text itself.
pub fn private_out<'a>(text: &'a str, name: &str) -> Cow<'a, str> {
    if !crate::own::output::mentions_marker(text) {
        return Cow::Borrowed(text);
    }
    match crate::own::output::strip_for_export(text) {
        Ok((own, left)) => {
            if own == text {
                return Cow::Borrowed(text);
            }
            // (a note that the export reads twice, an embed of it in two places, leaves its versions out once)
            if !QUIET.with(|q| q.get()) && (name.is_empty() || COUNTED.with(|c| c.borrow_mut().insert(name.to_string()))) {
                LEFT_OUT.with(|c| c.set(c.get() + left));
            }
            Cow::Owned(own)
        }
        Err(e) => {
            let who = if name.is_empty() { "a note".to_string() } else { format!("“{name}”") };
            if !QUIET.with(|q| q.get()) {
                REFUSED.with(|r| r.borrow_mut().push(format!("{who} is not exported: line {} has a marker of your version without its partner, so Shale cannot tell what is private", e.line)));
            }
            Cow::Owned(String::new())
        }
    }
}

/// A note's text for something that is not the output (a title, an anchor, a property, a bibliography of the top note): the same stripping, **not counted and not recorded**.
pub fn note_text_quiet<'a>(vault: &'a crate::vault::Vault, rel: &std::path::Path) -> Cow<'a, str> {
    quietly(|| note_text(vault, rel))
}

/// The notices of one note for a book or a site: the refusal, the doubts about its comments (and those of the notes it embeds), then the versions left out ("name: 2 of your versions were not exported").
pub fn notices(name: &str) -> Vec<String> {
    let mut out = take_refused();
    out.extend(take_comment_notices());
    out.extend(left_out_note(name));
    out
}

/// The words of the refusal of a note whose markers of the person's versions have a partner missing (OWN-020), or None: for a book or a site that leaves such a note out before it
/// reads anything of it. `name` is the note's.
pub fn refusal(vault: &crate::vault::Vault, rel: &std::path::Path) -> Option<String> {
    let text = &vault.notes.get(rel)?.text;
    if !crate::own::output::mentions_marker(text) {
        return None;
    }
    let e = crate::own::output::strip_for_export(text).err()?;
    Some(format!("“{}” is left out: line {} has a marker of your version without its partner, so Shale cannot tell what is private", crate::vault::rel_to_string(rel), e.line))
}

/// Why the vault could not read the note `rel` as text (damaged UTF-8, no permission), or None when it could (#1488): its text is empty then.
pub fn unreadable(vault: &crate::vault::Vault, rel: &std::path::Path) -> Option<String> {
    vault.notes.get(rel)?.unreadable.clone()
}

/// "“name” could not be read (reason)": how every export names a note it cannot read, the start of its error or warning (#1488). Never the note's text.
pub fn could_not_read(name: &str, why: &str) -> String {
    format!("“{name}” could not be read ({why})")
}

/// What names the notes `rels` that cannot be read, in one phrase (#1488): one note with its reason, several by name (the first three, then "and N more"). None for none.
pub fn unreadable_phrase(vault: &crate::vault::Vault, rels: &[std::path::PathBuf]) -> Option<String> {
    const NAMED: usize = 3;
    match rels {
        [] => None,
        [one] => Some(could_not_read(&crate::vault::rel_to_string(one), &unreadable(vault, one).unwrap_or_default())),
        _ => {
            let shown = rels.iter().take(NAMED).map(|r| format!("“{}”", crate::vault::rel_to_string(r))).collect::<Vec<_>>().join(", ");
            let more = rels.len().saturating_sub(NAMED);
            Some(format!("{} notes could not be read ({shown}{})", rels.len(), if more > 0 { format!(" and {more} more") } else { String::new() }))
        }
    }
}

/// The words for a book or a board that leaves the note `rel` out because it cannot be read, or None (#1488).
pub fn unreadable_left_out(vault: &crate::vault::Vault, rel: &std::path::Path) -> Option<String> {
    let why = unreadable(vault, rel)?;
    Some(format!("{}, so it is left out", could_not_read(&crate::vault::rel_to_string(rel), &why)))
}

/// An embed of the note `name`, which cannot be read, was written as words in its place: the export's warnings say so once for the note (#1488). Nothing for a quiet reading.
pub fn unreadable_embed(name: &str, why: &str) {
    if !QUIET.with(|q| q.get()) && CHECKED.with(|c| c.borrow_mut().insert(format!("{name}\0unreadable"))) {
        COMMENT_NOTICES.with(|c| c.borrow_mut().push(format!("{}, so its embed is left out", could_not_read(name, why))));
    }
}

/// A note of the vault as an export reads it: [`private_out`] of its text. **The one accessor** that the code of the exports uses instead of `vault.notes[..].text`.
pub fn note_text<'a>(vault: &'a crate::vault::Vault, rel: &std::path::Path) -> Cow<'a, str> {
    match vault.notes.get(rel) {
        Some(n) => private_out(&n.text, &crate::vault::rel_to_string(rel)),
        None => Cow::Borrowed(""),
    }
}

/// [`left_out_words`] for the note `name` (what a book or a site says per note), and the count starts again.
pub fn left_out_note(name: &str) -> Option<String> {
    left_out_words(take_left_out(), "exported").map(|w| format!("{name}: {w}"))
}

/// The text of a note as an export reads it.
pub fn prepare_for_export(text: &str) -> Cow<'_, str> {
    prepare_with_block_marks(text, &|_| String::new())
}

/// [`prepare_for_export`], with the marker `^id` of every block ID turned into `mark(id)` (the ID in lower
/// case) instead of taken out: the site makes an anchor of it (LINK-009, #756).
pub fn prepare_with_block_marks<'a>(text: &'a str, mark: &dyn Fn(&str) -> String) -> Cow<'a, str> {
    // the check line, the markers of the person's versions and what is between them never leave the note (OWN-020); how many were left out is counted for the export's result
    match private_out(text, "") {
        Cow::Borrowed(t) => prepare_inner(t, mark),
        Cow::Owned(own) => Cow::Owned(prepare_inner(&own, mark).into_owned()),
    }
}

fn prepare_inner<'a>(text: &'a str, mark: &dyn Fn(&str) -> String) -> Cow<'a, str> {
    let stripped = super::comments::strip(text);
    // the `^id` markers of blocks (LINK-009) come out after the comments, so one in a comment is gone already
    let stripped = match super::blocks::replace(&stripped, mark) {
        Cow::Owned(s) => Cow::Owned(s),
        Cow::Borrowed(_) => stripped,
    };
    let flat = match crate::carousel::flatten(&stripped) {
        Cow::Owned(s) => Some(s),
        Cow::Borrowed(_) => None,
    };
    let flat = flat.map_or(stripped, Cow::Owned);
    // a `<details>` block is printed open, its title a bold line (EDIT-188)
    let flat = match super::details::flatten(&flat) {
        Cow::Owned(s) => Cow::Owned(s),
        Cow::Borrowed(_) => flat,
    };
    // the inline footnotes `^[text]` become references with definitions at the end (EDIT-167)
    let noted = match super::inline_notes_as_definitions(&flat) {
        Cow::Owned(s) => Cow::Owned(s),
        Cow::Borrowed(_) => flat,
    };
    // a link to a calendar event means nothing outside Shale: its words are written (CAL-056)
    match crate::event_link::drop_links(&noted) {
        Cow::Owned(s) => Cow::Owned(s),
        Cow::Borrowed(_) => noted,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: OWN-020
    #[test]
    fn own_020_an_export_reads_a_note_without_its_line_and_the_versions_of_the_person_and_counts_them() {
        take_left_out();
        let plain = "# T\n\nbody\n";
        let note = format!("{plain}\n<!-- shale: mine -->\nSECRET\n<!-- /shale: mine -->\n\n<!-- shale: mine -->\nSECOND\n<!-- /shale: mine -->\n\n<!-- shale: check 1 sha256-64 a=0123456789abcdef -->\n");
        let read = prepare_for_export(&note);
        assert_eq!(&*read, &*prepare_for_export(plain));
        assert!(!read.contains("SECRET") && !read.contains("SECOND") && !read.contains("shale"), "{read}");
        assert_eq!(left_out_words(take_left_out(), "exported").as_deref(), Some("2 of your versions were not exported"));
        assert_eq!(take_left_out(), 0, "taken once");
        // a note without any: nothing counted
        prepare_for_export(plain);
        assert_eq!(take_left_out(), 0);
    }

    // spec: OWN-020
    #[test]
    fn own_020_what_an_export_that_failed_or_a_preview_left_behind_never_reaches_the_next_export_and_a_refused_note_reads_as_nothing() {
        let with = "# T\n\n<!-- shale: mine -->\nSECRET\n<!-- /shale: mine -->\n";
        prepare_for_export(with);
        // an export that ended in an error never took its count: the next one begins clean
        begin();
        prepare_for_export("# T\n\nplain\n");
        assert_eq!(take_left_out(), 0);
        assert!(take_refused().is_empty());
        // a note whose marker has no partner: nothing of it is read, and the refusal names the line
        begin();
        let read = prepare_for_export("# T\n\n<!-- shale: mine -->\nSECRET\n");
        assert!(!read.contains("SECRET"));
        let refused = refused_as_error().unwrap_err();
        assert!(refused.contains("line 3"), "{refused}");
        assert_eq!(refused_as_error(), Ok(()), "taken once");
        // a quiet reading counts nothing
        begin();
        quietly(|| prepare_for_export(with));
        assert_eq!(take_left_out(), 0);
    }
}
