//! The list of the notes and the list of the people opened at a place in a text (EDIT-330): what the typed `[[` and `[[p ` list, shown as the list of
//! a link source is (`at.rs`). A pick writes the whole link; a row that is new also makes the note or the contact, as in the typed list.

use super::LinkAssist;
use crate::link_prefix::{Listing, Row};
use crate::vault::Vault;

/// The owners of the two lists for [`LinkAssist::ask_at`]; no add-on can have a name with a colon in front.
pub const NOTES: &str = ":notes";
pub const PEOPLE: &str = ":people";

/// What the rows of an open list were made from: the text typed and the names of the vault.
#[derive(Default)]
pub(super) struct Names {
    made: Option<(String, (u64, u64))>,
    /// for each row: the text of its link, and whether what it names exists
    rows: Vec<(String, bool)>,
}

impl LinkAssist {
    /// Puts the rows for `query` into the list, when the query or the vault changed.
    pub(super) fn fill_names(&mut self, vault: &Vault, people: bool, query: &str, names: &mut Names) {
        // a name with one of these would end the link or point into the note: none is searched for or made
        let query = query.split(['[', ']', '|', '#', '^', '\\']).collect::<Vec<_>>().join(" ");
        let query = query.split_whitespace().collect::<Vec<_>>().join(" ");
        let query = query.as_str();
        let key = (query.to_string(), crate::name_match::stamp(vault));
        if names.made.as_ref() == Some(&key) {
            return;
        }
        let (mut list, mut labels) = if people { self.people_list(vault, query) } else { self.notes_list(vault, query, false) };
        if self.links_only {
            let keep = list.iter().take_while(|(_, exists)| *exists).count();
            list.truncate(keep);
            labels.truncate(keep);
        }
        let header = if people { crate::i18n::tr("menu-link-person") } else { crate::i18n::tr("menu-link-note") };
        let rows = list.iter().zip(labels).map(|((name, _), label)| Row { label, detail: String::new(), link: name.clone(), download: None }).collect();
        self.ext.listing = Listing { header, rows, hint: None };
        self.ext.sel = 0;
        names.rows = list;
        names.made = Some(key);
    }
}

impl Names {
    /// Whether what the row with this link names exists.
    pub(super) fn exists(&self, link: &str) -> bool {
        self.rows.iter().any(|(name, exists)| name == link && *exists)
    }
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
