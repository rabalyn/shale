//! Reading the bibliography of an export (EXT-072, #1044): the files a note or a book names, now and in
//! this thread, shared by the LaTeX and the Typst export (both add-ons to be) and so in the core.

use super::{reader, resolve, Effect};
use crate::vault::Vault;
use std::path::Path;

/// The bibliography in effect: what was read of the files, and the files themselves, which travel
/// in the work folder for biber.
pub struct Bib {
    pub(crate) effect: Effect,
    /// the name in the work folder and the bytes
    pub(crate) files: Vec<(String, Vec<u8>)>,
}

#[cfg(feature = "typst")]
impl Bib {
    /// The files of the bibliography: the name in the work folder and the bytes (the Typst export joins them, TYP-004).
    pub fn files(&self) -> &[(String, Vec<u8>)] {
        &self.files
    }
}

/// Read the bibliography of a note or a book's top folder note (`top`: its path and text), else the
/// vault's default, now and in this thread (an export reads a few files). `None` when no file could
/// be read; the sentences say why.
pub fn load_bib(vault: &Vault, top: Option<(&Path, &str)>, default: &str, book: bool) -> (Option<Bib>, Vec<String>) {
    load_bib_in(vault, top, default, book, 0)
}

/// [`load_bib`] for the book of its own number `seg` of an enclosing book (BOOK-026, #773): its files have names of their own.
pub fn load_bib_in(vault: &Vault, top: Option<(&Path, &str)>, default: &str, book: bool, seg: usize) -> (Option<Bib>, Vec<String>) {
    let wanted = if book { resolve::wanted_book(vault, top, default) } else { resolve::wanted(vault, top, default) };
    let mut messages = wanted.problems;
    let mut effect = Effect::default();
    let mut files = Vec::new();
    for rel in &wanted.files {
        let abs = vault.abs(rel);
        let modified = vault.file(rel).and_then(|f| f.modified);
        match (reader::read_file(&abs, modified), crate::fsutil::read(&abs)) {
            (Ok(index), Ok(bytes)) => {
                effect.files.push((rel.clone(), index));
                files.push((if seg == 0 { format!("bibliography-{}.bib", files.len() + 1) } else { format!("bibliography-b{seg}-{}.bib", files.len() + 1) }, bytes));
            }
            (Err(why), _) => messages.push(format!("The bibliography “{}” {why}: no bibliography is in effect from it", rel.display())),
            (_, Err(e)) => messages.push(format!("The bibliography “{}” cannot be read ({e}): no bibliography is in effect from it", rel.display())),
        }
    }
    (effect.in_effect().then_some(Bib { effect, files }), messages)
}
