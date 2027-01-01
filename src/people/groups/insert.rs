//! The text of an inserted group (PPL-041): the link to the group note, or the group block with all its people, one line for each
//! member in the order of `members`, without markers.

use super::block;
use super::model::{found_members, member_link};
use crate::file_drag::links::link_for;
use crate::vault::Vault;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// What is inserted for a group.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum How {
    /// one line: the link to the group note, as a person's link is written (TPL-067)
    Link,
    /// the group block of PPL-042
    People,
    /// the group block with an open tick box in front of every person (PPL-080)
    Boxes,
}

impl How {
    /// The answer of the question what to insert (PPL-041, PPL-080), by the number of its option.
    pub fn of_choice(i: usize) -> How {
        match i {
            0 => How::Link,
            1 => How::People,
            _ => How::Boxes,
        }
    }
}

/// The text for the group whose link is `group_link` and whose members' links are `people`.
pub fn text(how: How, group_link: &str, people: &[String]) -> String {
    match how {
        How::Link => group_link.to_string(),
        How::People => block::render(group_link, people, false),
        How::Boxes => block::render(group_link, people, true),
    }
}

/// The text to insert for the group note `group` in the note `from` (none: in no note, as a template for a new note), or None when the
/// vault has no such group note. The links are written as the vault writes links (LINK-020).
pub fn for_group(vault: &Vault, books: &[String], group: &Path, from: Option<&Path>, how: How) -> Option<String> {
    let group_link = link_for(vault, group, from)?;
    let people: Vec<String> = match how {
        How::Link => vec![],
        How::People | How::Boxes => {
            let note = vault.notes.get(group)?;
            // with the name the group writes for each (PPL-072)
            found_members(vault, books, group, &note.text).0.iter().filter_map(|(p, alias)| member_link(vault, p, alias.as_deref(), from)).collect()
        }
    };
    Some(text(how, &group_link, &people))
}

/// A group to be put into an attendee list (EDIT-481): its block without those who are in the list already.
pub struct ForBox {
    /// none: there is nobody to put in
    pub block: Option<String>,
    /// the names of the members who are in the list already, each left out of the block
    pub already: Vec<String>,
    /// the members no person note answers to (PPL-071)
    pub missing: Vec<String>,
}

/// The block of the group note `group` for a list of the note `from` that holds the person notes `present`. None when the vault has no
/// such group note.
pub fn for_box(vault: &Vault, books: &[String], group: &Path, from: Option<&Path>, present: &HashSet<PathBuf>) -> Option<ForBox> {
    let group_link = link_for(vault, group, from)?;
    let note = vault.notes.get(group)?;
    let (found, missing) = found_members(vault, books, group, &note.text);
    let (there, new): (Vec<_>, Vec<_>) = found.into_iter().partition(|(rel, _)| present.contains(rel));
    let people: Vec<String> = new.iter().filter_map(|(p, alias)| member_link(vault, p, alias.as_deref(), from)).collect();
    let already = there.iter().map(|(rel, alias)| alias.clone().unwrap_or_else(|| rel.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default())).collect();
    let block = (!people.is_empty()).then(|| text(How::People, &group_link, &people));
    Some(ForBox { block, already, missing })
}

/// The members of the group note `group` that no person note answers to, by the name written for each (PPL-071): a block of its people
/// is without them.
pub fn not_found(vault: &Vault, books: &[String], group: &Path) -> Vec<String> {
    vault.notes.get(group).map_or_else(Vec::new, |note| found_members(vault, books, group, &note.text).1)
}
