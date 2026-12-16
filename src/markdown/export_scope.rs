//! What an export may show of the notes it writes into a page (SITE-106, #1503): the exports of one note or a book show every note
//! ([`Scope::All`]); the website shows only the notes it publishes ([`Scope::Only`]). It is a required argument of
//! [`super::export_embeds::expand`], so no caller can forget to say which it is.
//!
//! The site tells what it publishes through a [`Judge`]; the scope also keeps what the expansion did on the way (the text files written
//! out, for the personal-data check, and the warnings, which are the only place where the name of a note that is held back is said).

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// What the site publishes, as the expansion asks.
pub trait Judge {
    /// Whether the note is published (the final set: chosen, and not held back, refused or unreadable).
    fn note(&self, rel: &Path) -> bool;
    /// The title of a published note's page.
    fn title(&self, rel: &Path) -> Option<String>;
    /// Whether the text of a file of the vault may be written into a page: the privacy tests the site also makes before it copies a file.
    fn text_file(&self, rel: &Path) -> bool;
    /// `text`, found in the note `from`, with its links taken out: a link to a published note is its shown text, any other its alias or nothing.
    fn flatten(&self, from: &Path, text: &str) -> String;
    /// The lines of the text of a note (counted from 0) that hold a part of a tag over several lines, or a link definition whose address is not a web address.
    fn address_lines(&self, text: &str) -> BTreeSet<usize>;
}

/// A judge with what the expansion collected.
pub struct Published<'a> {
    judge: &'a dyn Judge,
    files: RefCell<BTreeSet<PathBuf>>,
    warnings: RefCell<Vec<String>>,
}

impl<'a> Published<'a> {
    pub fn new(judge: &'a dyn Judge) -> Self {
        Published { judge, files: RefCell::new(BTreeSet::new()), warnings: RefCell::new(Vec::new()) }
    }

    /// The text files that were written into pages so far.
    pub fn files(&self) -> Vec<PathBuf> {
        self.files.borrow().iter().cloned().collect()
    }

    /// The warnings said so far; the list starts again.
    pub fn take_warnings(&self) -> Vec<String> {
        std::mem::take(&mut *self.warnings.borrow_mut())
    }
}

/// Which notes an export may show.
#[derive(Clone, Copy)]
pub enum Scope<'a> {
    /// every note of the vault
    All,
    /// only the published ones
    Only(&'a Published<'a>),
}

/// The only words that say a note or file is not shown in the site: they do not tell whether it exists, is private or cannot be read.
pub const NOT_AVAILABLE: &str = "Embedded note not available";
/// The same for a text file.
pub const FILE_NOT_AVAILABLE: &str = "Embedded file not available";
/// The words in place of a list that cannot be shown in the site (its reason is in the warnings).
pub const LIST_NOT_AVAILABLE: &str = "This list cannot be shown";

impl Scope<'_> {
    /// Whether this is the site's scope: the words that name a target are neutral then.
    pub fn is_site(self) -> bool {
        matches!(self, Scope::Only(_))
    }

    /// Whether the note may be shown.
    pub fn note(self, rel: &Path) -> bool {
        match self {
            Scope::All => true,
            Scope::Only(p) => p.judge.note(rel),
        }
    }

    /// Whether the text of the file may be written into a page; when it may, the file is kept for the personal-data check.
    pub fn text_file(self, rel: &Path) -> bool {
        match self {
            Scope::All => true,
            Scope::Only(p) => {
                let ok = p.judge.text_file(rel);
                if ok {
                    p.files.borrow_mut().insert(rel.to_path_buf());
                }
                ok
            }
        }
    }

    /// The title of a listed note: its page title in the site (it has no link in it), as stored otherwise.
    pub fn title(self, rel: &Path, stored: &str) -> String {
        match self {
            Scope::All => stored.to_string(),
            Scope::Only(p) => p.judge.title(rel).unwrap_or_default(),
        }
    }

    /// `text` found in the note `from`, with the links taken out in the site; as it is otherwise.
    pub fn flatten(self, from: &Path, text: &str) -> String {
        match self {
            Scope::All => text.to_string(),
            Scope::Only(p) => p.judge.flatten(from, text),
        }
    }

    /// The lines of the text of a note that a list may not show, because they hold an address that no link of the line stands for; none outside the site.
    pub fn address_lines(self, text: &str) -> BTreeSet<usize> {
        match self {
            Scope::All => BTreeSet::new(),
            Scope::Only(p) => p.judge.address_lines(text),
        }
    }

    /// Say something in the warnings of the site (once); nothing for the other exports, which show everything.
    pub fn warn(self, text: String) {
        if let Scope::Only(p) = self {
            let mut w = p.warnings.borrow_mut();
            if !w.contains(&text) {
                w.push(text);
            }
        }
    }
}
