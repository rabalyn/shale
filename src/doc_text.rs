//! The text of an open note and its revision (EDIT-291, #399, #1104).
//!
//! What is worked out of the whole text of the open note (the book view of a thesis, its heading numbers) was kept under a hash of the
//! text, which a frame made again, and a note of 100 000 lines is 5 MB. [`DocText`] keeps a revision beside the text instead: a number from
//! one counter for all notes, which moves whenever the text may have changed, so a reader compares a number, and a revision of one text is
//! never that of another (a note read again from disk gets a new one too).
//!
//! **No writer can be missed**: the text is reached through `Deref` for reading and `DerefMut` for writing, and `DerefMut` moves the
//! revision. The one reader that must pass a `&mut String` every frame without writing, the text box, goes through [`DocText::edit`], which
//! moves it only when the editor says it changed the text (the editor's own copy of the text is compared with it every frame, so a change
//! it did not report is found there, `editor::window`).

use std::ops::{Deref, DerefMut};
use std::sync::atomic::{AtomicU64, Ordering};

/// The last revision given out.
static LAST: AtomicU64 = AtomicU64::new(0);

/// A revision no text has had.
pub(crate) fn fresh() -> u64 {
    LAST.fetch_add(1, Ordering::Relaxed) + 1
}

/// A text and the revision of it.
#[derive(Debug, Default)]
pub struct DocText {
    text: String,
    rev: u64,
}

impl DocText {
    pub fn new(text: String) -> DocText {
        DocText { text, rev: fresh() }
    }

    /// The revision: another one whenever the text may have changed, never one of another text.
    pub fn rev(&self) -> u64 {
        self.rev
    }

    /// Let `f` change the text and say (by `changed`, of what it gives back) whether it did: only then the revision moves. Gives back the
    /// revision before and what `f` gave.
    pub fn edit<R>(&mut self, f: impl FnOnce(&mut String) -> R, changed: impl FnOnce(&R) -> bool) -> (u64, R) {
        let before = self.rev;
        let out = f(&mut self.text);
        if changed(&out) {
            self.rev = fresh();
        }
        (before, out)
    }
}

impl Deref for DocText {
    type Target = String;

    fn deref(&self) -> &String {
        &self.text
    }
}

impl DerefMut for DocText {
    fn deref_mut(&mut self) -> &mut String {
        self.rev = fresh();
        &mut self.text
    }
}

impl std::fmt::Display for DocText {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.text.fmt(f)
    }
}

/// The text is compared as a text (the revision is no part of it).
impl PartialEq for DocText {
    fn eq(&self, other: &DocText) -> bool {
        self.text == other.text
    }
}

impl PartialEq<str> for DocText {
    fn eq(&self, other: &str) -> bool {
        self.text == other
    }
}

impl PartialEq<&str> for DocText {
    fn eq(&self, other: &&str) -> bool {
        self.text == *other
    }
}

impl PartialEq<String> for DocText {
    fn eq(&self, other: &String) -> bool {
        &self.text == other
    }
}

impl PartialEq<DocText> for String {
    fn eq(&self, other: &DocText) -> bool {
        *self == other.text
    }
}

impl PartialEq<DocText> for &str {
    fn eq(&self, other: &DocText) -> bool {
        *self == other.text
    }
}

impl From<String> for DocText {
    fn from(text: String) -> DocText {
        DocText::new(text)
    }
}

impl From<&str> for DocText {
    fn from(text: &str) -> DocText {
        DocText::new(text.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: EDIT-291
    #[test]
    fn edit_291_every_writer_moves_the_revision_and_a_read_does_not() {
        let mut a = DocText::from("one");
        let b = DocText::from("one");
        let r = a.rev();
        assert_ne!(r, b.rev(), "the revision of one text is never that of another");
        assert_eq!((a.len(), a.as_str(), a.rev()), (3, "one", r), "a read keeps it");
        a.push('!');
        let after_push = a.rev();
        assert_ne!(after_push, r, "a write through DerefMut moves it");
        *a = String::from("new");
        assert_ne!(a.rev(), after_push, "so does an assignment");
        let r = a.rev();
        assert!(!a.edit(|_| false, |c| *c).1);
        assert_eq!(a.rev(), r, "an edit that says it changed nothing keeps it");
        a.edit(|t| t.push('x'), |_| true);
        assert_ne!(a.rev(), r, "one that says it changed the text moves it");
    }
}
