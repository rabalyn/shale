//! The people of the event dialog (CAL-048, CAL-051, CAL-052, #1306): the calendar may not use the address books (ADR-0066), so this is where the
//! people of every address book become the list the dialog suggests from, and where the new attendees of a saved event get their person notes.

use super::ShaleApp;
use crate::calendar::attendees::{Chip, GroupOffer, Member, People};
use crate::i18n::{tr_args, tr_count};
use crate::import::people::{clean_name, emails_in, ensure_note, people_list, Contacts, Person, Role};
use crate::markdown::front_matter_head;
use crate::people::groups::model::{book_name, found_members, is_person_note, labelled};
use crate::vault::{name_key, rel_to_string, Vault};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// The addresses of a person note: those of the person, and the others in it. The properties say whose they are; the text below can name somebody
/// else, so its addresses are the person's only when the properties have none (`- **E-mail:** …`).
fn own_addresses(text: &str) -> (Vec<String>, Vec<String>) {
    let head = front_matter_head(text);
    let (own, below) = (emails_in(head), emails_in(&text[head.len()..]));
    if own.is_empty() {
        (below, own)
    } else {
        (own, below)
    }
}

/// The groups of the address books as the dialog offers them (CAL-060), each under its label (PPL-041), with every member that has a person
/// note; a group with none is not offered.
fn group_offers(v: &Vault, books: &[String], named: &[(String, String)]) -> Vec<GroupOffer> {
    let groups = labelled(v, books, named);
    if groups.is_empty() {
        return vec![];
    }
    let name_of = |rel: &Path| rel.file_stem().map(|s| clean_name(&s.to_string_lossy())).unwrap_or_default();
    // how many persons of one book have one name
    let mut namesakes: HashMap<(String, Option<&str>), usize> = HashMap::new();
    for rel in v.notes.keys().filter(|rel| is_person_note(v, books, rel)) {
        *namesakes.entry((name_key(&name_of(rel)), book_name(rel, named))).or_insert(0) += 1;
    }
    let member = |rel: &PathBuf| {
        let name = name_of(rel);
        let book = book_name(rel, named);
        let alone = namesakes.get(&(name_key(&name), book)).is_some_and(|n| *n == 1);
        let apart = book.filter(|_| alone).map_or_else(|| rel_to_string(rel), str::to_string);
        let (addresses, mentioned) = v.notes.get(rel).map_or_else(Default::default, |n| own_addresses(&n.text));
        Member { id: rel_to_string(rel), name, addresses, mentioned, apart }
    };
    let offer = |(group, label): (PathBuf, String)| -> Option<GroupOffer> {
        let note = v.notes.get(&group)?;
        let members: Vec<Member> = found_members(v, books, &group, &note.text).0.iter().map(|(rel, _)| member(rel)).collect();
        (!members.is_empty()).then_some(GroupOffer { name: label, members })
    };
    groups.into_iter().filter_map(offer).collect()
}

impl ShaleApp {
    /// The people and groups of every address book (PPL-001) and whether new people can be made in one (CAL-048, CAL-052, CAL-060).
    pub(crate) fn event_people(&self) -> People {
        let Some(v) = self.vault.as_ref() else { return People::default() };
        let books = self.vdata.settings.book_folders();
        let groups = group_offers(v, &books, &self.vdata.settings.book_names());
        People { candidates: people_list(v, &books), groups, has_book: !self.own_books().is_empty() }
    }

    /// The person notes of the new attendees of an event that was saved (CAL-051): each in the own address book of PPL-001 (`ensure_note`, PPL-003),
    /// unless a note of theirs is there by then (an address or a name that a book has). The words for a toast: how many were made, or why none was
    /// (CAL-052); none when there was nobody new.
    pub(crate) fn make_event_people(&mut self, chips: &[Chip]) -> Option<String> {
        if chips.is_empty() {
            return None;
        }
        if self.vault.is_none() || self.own_books().is_empty() {
            return Some(tr_count("event-people-no-book", chips.len()));
        }
        let (dir, books) = (self.vdata.settings.new_contact_folder(), self.vdata.settings.book_folders());
        // tried once, never waited for (SYNC-160): busy, no note is made and the toast says so
        let Some(tree) = self.try_hold_sync_tree() else { return Some(crate::i18n::tr("templates-tree-busy")) };
        let (mut made, mut failed) = (0, Vec::new());
        for c in chips {
            let person = Person { name: c.shown().to_string(), email: c.address.to_lowercase(), role: Role::Attendee, existing: None, on: true };
            let Some(v) = self.vault.as_mut() else { break };
            let there = Contacts::index(v, &books).find(&person.name, &person.email).is_some();
            match ensure_note(&tree, v, &dir, &books, &person) {
                Ok(rel) if !there => {
                    made += 1;
                    self.stamp_book_note(&tree, &rel);
                }
                Ok(_) => {}
                Err(why) => failed.push(tr_args("event-people-failed", &[("name", person.name.as_str()), ("why", why.as_str())])),
            }
        }
        let mut words = failed;
        if made > 0 {
            words.insert(0, tr_count("event-people-added", made));
        }
        (!words.is_empty()).then(|| words.join(" "))
    }
}
