//! Which notes are in an address book (PPL-001): the one place that compares a note's path with the folders of the books.

use crate::vault::rel_to_string;
use std::path::Path;

/// The lower-cased folder prefixes (`folder/`) of the address books `dirs`.
pub fn prefixes<S: AsRef<str>>(dirs: &[S]) -> Vec<String> {
    dirs.iter().map(|d| d.as_ref().trim().trim_matches('/')).filter(|d| !d.is_empty()).map(|d| format!("{}/", d.to_lowercase())).collect()
}

/// Is the note `rel` in one of the address books `dirs` (a contact note)?
pub fn in_books<S: AsRef<str>>(rel: &Path, dirs: &[S]) -> bool {
    let rel = rel_to_string(rel).to_lowercase();
    prefixes(dirs).iter().any(|x| rel.starts_with(x))
}
