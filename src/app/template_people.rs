//! The question for people of a template (TPL-089, TPL-067): who can be offered from the address books, and how an answer is
//! written into the note.

use crate::import::people::{in_books, Contacts};
use crate::templates::plain_name;
use crate::vault::{name_key, Vault};

/// The names of the person notes of every address book (PPL-001, ZAM-060), sorted by name, each name once.
pub(super) fn people_names(vault: &Vault, books: &[String]) -> Vec<String> {
    let mut names: Vec<String> = vault.notes.keys().filter(|rel| in_books(rel, books)).filter_map(|rel| rel.file_stem().map(|s| s.to_string_lossy().into_owned())).collect();
    names.sort_by_cached_key(|n| (name_key(n), n.clone()));
    names.dedup_by(|a, b| name_key(a) == name_key(b));
    names
}

/// The line of one person of the answer (TPL-067): a link, as the vault writes links, when `name` is the name of a person note
/// (PPL-002, by name); else the name as plain text, which no link to a missing note comes from.
pub(super) fn person_line(vault: &Vault, books: &[String], name: &str) -> String {
    let found = Contacts::index(vault, books).find(name, "");
    match found.and_then(|rel| crate::file_drag::links::link_for(vault, &rel, None)) {
        Some(link) => link,
        None => plain_name(name),
    }
}

impl super::ShaleApp {
    /// What the step of a question for people lists (PAL-041): the person notes of every address book of the vault.
    pub(super) fn template_people(&self) -> Vec<String> {
        self.vault.as_ref().map(|v| people_names(v, &self.vdata.settings.book_folders())).unwrap_or_default()
    }

    /// The lines of the answer to a question for people, one per name picked or typed (TPL-067, TPL-068).
    pub(super) fn template_person_lines(&self, names: &[String]) -> Vec<String> {
        let books = self.vdata.settings.book_folders();
        names.iter().map(|n| self.vault.as_ref().map_or_else(|| plain_name(n), |v| person_line(v, &books, n))).collect()
    }
}

impl super::ShaleApp {
    /// The answer of the step of a question for people (PAL-041): a name is one more person and the question is asked again, an empty
    /// field ends it and the question is answered with the lines of the people.
    pub(super) fn answer_people_question(&self, flow: &mut crate::templates::Flow, last: &crate::palette::Answer) {
        let name = match last {
            crate::palette::Answer::Text(t) => t.trim().to_string(),
            _ => String::new(),
        };
        if name.is_empty() {
            let lines = self.template_person_lines(flow.picked());
            flow.answer_people(&lines);
        } else if !flow.picked().iter().any(|p| name_key(p) == name_key(&name)) {
            flow.pick(name);
        }
    }
}
