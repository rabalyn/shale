//! The text of an inserted group (PPL-041): the link to the group note, or the group block with all its people, one line for each
//! member in the order of `members`, without markers.

use super::block;
use super::model::{found_members, member_link};
use crate::file_drag::links::link_for;
use crate::vault::Vault;
use std::path::Path;

/// What is inserted for a group.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum How {
    /// one line: the link to the group note, as a person's link is written (TPL-067)
    Link,
    /// the group block of PPL-042
    People,
}

/// The text for the group whose link is `group_link` and whose members' links are `people`.
pub fn text(how: How, group_link: &str, people: &[String]) -> String {
    match how {
        How::Link => group_link.to_string(),
        How::People => block::render(group_link, people),
    }
}

/// The text to insert for the group note `group` in the note `from` (none: in no note, as a template for a new note), or None when the
/// vault has no such group note. The links are written as the vault writes links (LINK-020).
pub fn for_group(vault: &Vault, books: &[String], group: &Path, from: Option<&Path>, how: How) -> Option<String> {
    let group_link = link_for(vault, group, from)?;
    let people: Vec<String> = match how {
        How::Link => vec![],
        How::People => {
            let note = vault.notes.get(group)?;
            // with the name the group writes for each (PPL-072)
            found_members(vault, books, group, &note.text).0.iter().filter_map(|(p, alias)| member_link(vault, p, alias.as_deref(), from)).collect()
        }
    };
    Some(text(how, &group_link, &people))
}

/// The members of the group note `group` that no person note answers to, by the name written for each (PPL-071): a block of its people
/// is without them.
pub fn not_found(vault: &Vault, books: &[String], group: &Path) -> Vec<String> {
    vault.notes.get(group).map_or_else(Vec::new, |note| found_members(vault, books, group, &note.text).1)
}
