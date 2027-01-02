//! The list of the notes and the list of the people opened at a place in a text (EDIT-330): what the typed `[[` and `[[p ` list, shown as the list of
//! a link source is (`at.rs`). A pick writes the whole link; a row that is new also makes the note or the contact, as in the typed list.

use super::LinkAssist;
use crate::link_prefix::{Listing, Row};
use crate::vault::Vault;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// The owners of the two lists for [`LinkAssist::ask_at`]; no add-on can have a name with a colon in front.
pub const NOTES: &str = ":notes";
pub const PEOPLE: &str = ":people";

/// What the rows of an open list were made from: the text typed and the names of the vault.
#[derive(Default)]
pub(super) struct Names {
    made: Option<(String, (u64, u64))>,
    /// for each row: the text of its link, and whether what it names exists
    rows: Vec<(String, bool)>,
    /// the rows that are contact groups: the text of the link and the group note
    groups: Vec<(String, PathBuf)>,
}

impl LinkAssist {
    /// The rows for `query`, when the query or the vault changed since `names` was filled.
    pub(super) fn fill_names(&mut self, vault: &Vault, people: bool, query: &str, names: &mut Names, (present, groups): (&dyn Fn() -> HashSet<PathBuf>, &dyn Fn() -> bool)) -> Option<Listing> {
        // a name with one of these would end the link or point into the note: none is searched for or made
        let query = query.split(['[', ']', '|', '#', '^', '\\']).collect::<Vec<_>>().join(" ");
        let query = query.split_whitespace().collect::<Vec<_>>().join(" ");
        let query = query.as_str();
        let key = (query.to_string(), crate::name_match::stamp(vault));
        if names.made.as_ref() == Some(&key) {
            return None;
        }
        let (mut list, mut labels, all_in) = if people {
            self.people_list(vault, query, &present())
        } else {
            let (list, labels) = self.notes_list(vault, query, false);
            (list, labels, false)
        };
        if self.links_only {
            let keep = list.iter().take_while(|(_, exists)| *exists).count();
            list.truncate(keep);
            labels.truncate(keep);
        }
        // where a list takes people, a group is one to be put in with all of them (EDIT-481)
        names.groups.clear();
        if people && groups() {
            // made only when a row is a group: it looks at every note of the books
            let mut labelled = None;
            for ((link, exists), label) in list.iter().zip(labels.iter_mut()) {
                let target = link.split('|').next().unwrap_or(link);
                let Some(rel) = exists.then(|| vault.resolve(target, None)).flatten().filter(|rel| crate::people::groups::model::is_group_note(vault, &self.books, rel)) else { continue };
                let n = vault.notes.get(&rel).map_or(0, |note| crate::people::groups::model::person_notes(vault, &self.books, &rel, &note.text).len());
                let all = labelled.get_or_insert_with(|| crate::people::groups::model::labelled(vault, &self.books, &self.book_names));
                let name = all.iter().find(|(group, _)| *group == rel).map(|(_, shown)| shown.clone()).unwrap_or_default();
                *label = crate::i18n::tr_args("attendees-group-row", &[("name", name.as_str()), ("people", crate::i18n::tr_count("attendees-group-people", n).as_str())]);
                names.groups.push((link.clone(), rel));
            }
        }
        let header = if people { crate::i18n::tr("menu-link-person") } else { crate::i18n::tr("menu-link-note") };
        let rows = list.iter().zip(labels).map(|((name, _), label)| Row { label, detail: String::new(), link: name.clone(), download: None }).collect();
        names.rows = list;
        names.made = Some(key);
        let hint = all_in.then(|| crate::i18n::tr("attendees-already"));
        Some(Listing { header, rows, hint })
    }
}

impl Names {
    /// The group note the row with this link puts in, when it is one.
    pub(super) fn group(&self, link: &str) -> Option<PathBuf> {
        self.groups.iter().find(|(name, _)| name == link).map(|(_, rel)| rel.clone())
    }

    /// Whether what the row with this link names exists.
    pub(super) fn exists(&self, link: &str) -> bool {
        self.rows.iter().any(|(name, exists)| name == link && *exists)
    }
}

/// The person notes of who is in the attendee list of line `line` of `text`, the note `note`, already (EDIT-475): where its tick
/// lines lead, without line `skip`.
pub(super) fn in_box(vault: &Vault, note: &Path, text: &str, line: usize, skip: Option<usize>) -> HashSet<PathBuf> {
    crate::callout::attendees::linked(text, line, skip).iter().filter_map(|target| vault.resolve(target, Some(note))).collect()
}

/// The link to `name`, with `selected` as its words. In a line of a table (`table`) the bar between them is written `\|`, so that it does not end the cell.
pub(super) fn wiki_link(name: &str, selected: Option<&str>, table: bool) -> String {
    let bar = if table { "\\|" } else { "|" };
    match selected {
        // (a bar in the words would begin another alias)
        Some(words) => format!("[[{name}{bar}{}]]", crate::link_prefix::label_text(words).replace('|', "¦")),
        None => format!("[[{name}]]"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    // spec: EDIT-475
    #[test]
    fn edit_475_the_box_is_read_when_the_typed_text_changes_and_not_every_frame() {
        let dir = test_dir::TestDir::new("la-box-read");
        std::fs::write(dir.join("a.md"), "x\n").unwrap();
        let vault = Vault::open(&dir).unwrap();
        let mut assist = LinkAssist::new(eframe::egui::Id::unique("box-read"));
        let (mut names, reads) = (Names::default(), Cell::new(0));
        let present = || {
            reads.set(reads.get() + 1);
            HashSet::new()
        };
        for query in ["a", "a", "a", "ab", "ab"] {
            assist.fill_names(&vault, true, query, &mut names, (&present, &|| false));
        }
        assert_eq!(reads.get(), 2);
    }
}
