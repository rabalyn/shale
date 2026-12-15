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
}

/// How many of the person's versions (blocks, OWN-009) the exports of this thread left out since the last call, and the count starts again. An export calls it after it has
/// read its notes and puts [`left_out_words`] into its warnings: the export never drops a person's version silently (OWN-020).
pub fn take_left_out() -> usize {
    LEFT_OUT.with(|c| c.replace(0))
}

/// What an export says of the versions it left out: "3 of your versions were not exported" (None for none).
pub fn left_out_words(n: usize, verb: &str) -> Option<String> {
    (n > 0).then(|| format!("{n} of your versions {} not {verb}", if n == 1 { "was" } else { "were" }))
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
    if !text.contains("<!-- shale:") && !text.contains("<!-- /shale:") {
        return prepare_inner(text, mark);
    }
    let (own, left) = crate::own::output::strip_for_export(text);
    if own == text {
        return prepare_inner(text, mark);
    }
    LEFT_OUT.with(|c| c.set(c.get() + left));
    Cow::Owned(prepare_inner(&own, mark).into_owned())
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
    match super::inline_notes_as_definitions(&flat) {
        Cow::Owned(s) => Cow::Owned(s),
        Cow::Borrowed(_) => flat,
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
}
