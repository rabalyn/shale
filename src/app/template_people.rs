//! The question for people of a template (TPL-089, TPL-067): who can be offered from the address books, and how an answer is
//! written into the note. The groups of the address books are offered too (PPL-041): picking one asks whether to insert the link
//! to the group or all its people.

use crate::i18n::tr;
use crate::import::people::Contacts;
use crate::people::books::in_books;
use crate::people::groups::insert::{self, How};
use crate::people::groups::{is_group, model};
use crate::templates::{plain_name, Flow};
use crate::vault::{name_key, Vault};
use std::path::PathBuf;

/// The names of the person notes of every address book (PPL-001, ZAM-060), sorted by name, each name once. A group is no person (PPL-039).
pub(super) fn people_names(vault: &Vault, books: &[String]) -> Vec<String> {
    let mut names: Vec<String> =
        vault.notes.iter().filter(|(rel, n)| in_books(rel, books) && !is_group(&n.text) && !model::is_second_copy(vault, rel)).filter_map(|(rel, _)| rel.file_stem().map(|s| s.to_string_lossy().into_owned())).collect();
    names.sort_by_cached_key(|n| (name_key(n), n.clone()));
    names.dedup_by(|a, b| name_key(a) == name_key(b));
    names
}

/// How a group is listed in the question, marked as a group: `Team A (group)`, by its label of [`model::labelled`] (PPL-041).
fn group_entry(label: &str) -> String {
    format!("{label} ({})", tr("group-list-suffix"))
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

/// How many members of a group were not found, and their names (PPL-071).
pub(super) fn missing_text(missing: &[String]) -> String {
    crate::i18n::tr_args("group-insert-missing", &[("n", missing.len().to_string().as_str()), ("names", missing.join(", ").as_str())])
}

/// The step that asks what to insert for a picked group (PPL-041, PPL-080): the link, all its people, or all with tick boxes.
pub(super) fn group_step(missing: &[String]) -> crate::palette::Step {
    // who the people would be without is said before the answer (PPL-071)
    let footer = if missing.is_empty() { String::new() } else { missing_text(missing) };
    crate::palette::Step::Choice { label: tr("group-insert-how"), options: vec![tr("group-insert-link"), tr("group-insert-people"), tr("group-insert-boxes")], header: String::new(), footer }
}

impl super::ShaleApp {
    /// The group notes of the address books, each with the label it is picked by (PPL-041).
    pub(super) fn groups_to_pick(&self) -> Vec<(PathBuf, String)> {
        let settings = &self.vdata.settings;
        self.vault.as_ref().map_or_else(Vec::new, |v| model::labelled(v, &settings.book_folders(), &settings.book_names()))
    }

    /// The group note a line of the list stands for, none for a name that is no group.
    fn group_of_entry(&self, entry: &str) -> Option<PathBuf> {
        self.groups_to_pick().into_iter().find(|(_, label)| group_entry(label) == entry).map(|(group, _)| group)
    }

    /// What the step of a question for people lists (PAL-041): the person notes of every address book of the vault, then its groups
    /// marked as groups (PPL-041).
    pub(super) fn template_people(&self) -> Vec<String> {
        let books = self.vdata.settings.book_folders();
        let Some(v) = self.vault.as_ref() else { return vec![] };
        people_names(v, &books).into_iter().chain(self.groups_to_pick().iter().map(|(_, label)| group_entry(label))).collect()
    }

    /// The members that the people of the group being asked about would be without (PPL-071).
    pub(super) fn asked_group_missing(&self, flow: &Flow) -> Vec<String> {
        let books = self.vdata.settings.book_folders();
        let asked = self.vault.as_ref().zip(flow.asked_group()).and_then(|(v, name)| Some((v, self.group_of_entry(name)?)));
        asked.map_or_else(Vec::new, |(v, group)| insert::not_found(v, &books, &group))
    }

    /// The lines of the answer to a question for people, one per name picked or typed (TPL-067, TPL-068); a group picked is its link or the
    /// group block with all its people, as it was answered (PPL-041, PPL-080).
    pub(super) fn template_person_lines(&self, flow: &Flow) -> Vec<String> {
        let books = self.vdata.settings.book_folders();
        flow.picked()
            .iter()
            .map(|n| {
                let Some(v) = self.vault.as_ref() else { return plain_name(n) };
                match (flow.group_answer(n), self.group_of_entry(n)) {
                    (Some(how), Some(group)) => insert::for_group(v, &books, &group, None, how).unwrap_or_else(|| plain_name(n)),
                    _ => person_line(v, &books, n),
                }
            })
            .collect()
    }
}

impl super::ShaleApp {
    /// The answer of the step of a question for people (PAL-041): a name is one more person and the question is asked again, an empty
    /// field ends it and the question is answered with the lines of the people. A group asks its own question first (PPL-041): the answer
    /// to that one comes here too, and is the choice of the link or of the people.
    pub(super) fn answer_people_question(&self, flow: &mut Flow, last: &crate::palette::Answer) {
        if let Some(entry) = flow.take_group_asked() {
            if let crate::palette::Answer::Choice(i) = last {
                flow.answer_group(entry, How::of_choice(*i));
            }
            return;
        }
        let name = match last {
            crate::palette::Answer::Text(t) => t.trim().to_string(),
            _ => String::new(),
        };
        if name.is_empty() {
            let lines = self.template_person_lines(flow);
            flow.answer_people(&lines);
        } else {
            // a person counts once by name; a group by the entry shown, which tells two of one name apart (PPL-041)
            let is_group = self.group_of_entry(&name).is_some();
            if flow.picked().iter().any(|p| if is_group { *p == name } else { name_key(p) == name_key(&name) }) {
                return;
            }
            if is_group {
                flow.ask_group(name);
            } else {
                flow.pick(name);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: SYNC-133
    #[test]
    fn sync_133_a_template_question_offers_no_conflict_copy_of_a_person_or_group() {
        let dir = test_dir::TestDir::new("template-copies");
        std::fs::create_dir_all(dir.join("Kontakte")).unwrap();
        for (name, text) in [("Anna", ""), ("Anna (conflict 2026-11-14 1200)", ""), ("Team", "---\nmembers: []\n---\n"), ("Team (conflict 2026-11-14 1200)", "---\nmembers: []\n---\n")] {
            std::fs::write(dir.join("Kontakte").join(format!("{name}.md")), text).unwrap();
        }
        let vault = Vault::open(&dir).unwrap();
        let books = vec!["Kontakte".to_string()];
        assert_eq!(people_names(&vault, &books), ["Anna"]);
        assert_eq!(model::labelled(&vault, &books, &[]), [(PathBuf::from("Kontakte").join("Team.md"), "Team".to_string())]);
    }
}
