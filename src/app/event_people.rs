//! The people of the event dialog (CAL-048, CAL-051, CAL-052, #1306): the calendar may not use the address books (ADR-0066), so this is where the
//! people of every address book become the list the dialog suggests from, and where the new attendees of a saved event get their person notes.

use super::ShaleApp;
use crate::calendar::attendees::{Chip, People};
use crate::i18n::{tr_args, tr_count};
use crate::import::people::{ensure_note, people_list, Contacts, Person, Role};

impl ShaleApp {
    /// The people of every address book (PPL-001) and whether new people can be made in one (CAL-048, CAL-052).
    pub(crate) fn event_people(&self) -> People {
        let Some(v) = self.vault.as_ref() else { return People::default() };
        let books = self.vdata.settings.book_folders();
        People { candidates: people_list(v, &books), has_book: !self.own_books().is_empty() }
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
