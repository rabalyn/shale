//! What the windows show of the link between a Zammad contact and an own contact (ZAM-066): an own contact says "Also in
//! Zammad: …" with the number of the tickets, a Zammad contact says "Own contact: …" and how it was found, and a possible
//! match (ZAM-064) offers Confirm and Reject.
//!
//! **Computed from the index, never stored:** the Zammad notes carry the link (`own-contact`, `matching.rs`); the own
//! notes carry nothing (ZAM-067), so the other direction, and the number of tickets of a contact (the ticket notes that name
//! it as `customer`, `owner` or in `people`), are read from the notes of the vault. The notes are looked at once per state
//! of the index ([`of_vault`]), not once per frame.

use super::matching::{parse_link, MANUAL, NONE, OWN_CONTACT, OWN_MATCH, OWN_POSSIBLE};
use crate::markdown;
use crate::vault::Vault;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::{Arc, Mutex};

/// A Zammad contact of an own contact.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Also {
    /// the note of the Zammad contact: vault-relative, `/`, without `.md` (a link target)
    pub path: String,
    pub name: String,
    /// the ticket notes that name the contact
    pub tickets: usize,
}

impl Also {
    /// `Max Mustermann · 3 tickets`
    pub fn label(&self) -> String {
        format!("{} · {}", self.name, tickets_text(self.tickets))
    }
}

/// `no tickets`, `1 ticket`, `3 tickets`
pub fn tickets_text(n: usize) -> String {
    match n {
        0 => "no tickets".into(),
        1 => "1 ticket".into(),
        n => format!("{n} tickets"),
    }
}

/// What a Zammad contact note says of the own contact.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OwnOf {
    /// the own note linked: its path (without `.md`) and name
    pub link: Option<(String, String)>,
    /// `id`, `email`, `name`, `manual`; empty when there is no link
    pub how: String,
    /// the own notes that fit and are not told apart (ZAM-064)
    pub possible: Vec<(String, String)>,
    /// the person rejected the match (`own-contact: none`)
    pub rejected: bool,
}

impl OwnOf {
    /// How the link was made, in words.
    pub fn how_text(&self) -> &'static str {
        match self.how.as_str() {
            "id" => "matched by user ID",
            "email" => "matched by e-mail address",
            "name" => "matched by name",
            MANUAL => "linked by you",
            _ => "",
        }
    }
}

/// The links of the vault's contacts, both ways.
#[derive(Debug, Default)]
pub struct Views {
    also: HashMap<String, Vec<Also>>,
    of: HashMap<String, OwnOf>,
}

/// A path as the maps key it: without `.md`, lower case.
fn key(path: &str) -> String {
    let p = path.trim();
    p.strip_suffix(".md").or_else(|| p.strip_suffix(".MD")).unwrap_or(p).to_lowercase()
}

/// The start of a note's text: where the front matter's `type` and `source` are.
pub(super) fn head(text: &str) -> &str {
    let end = (0..=text.len().min(4096)).rev().find(|i| text.is_char_boundary(*i)).unwrap_or(0);
    &text[..end]
}

impl Views {
    /// The views of the notes `notes` (path in the vault, text).
    pub fn build<'a>(notes: impl Iterator<Item = (&'a Path, &'a str)>) -> Views {
        let mut people: Vec<(String, String, OwnOf)> = Vec::new();
        let mut tickets: HashMap<String, usize> = HashMap::new();
        for (rel, text) in notes {
            let h = head(text);
            if !h.starts_with("---") || !h.contains("zammad") {
                continue;
            }
            let values = markdown::front_matter_values(text);
            let all = |k: &str| values.iter().find(|(key, _)| key == k).map(|(_, v)| v.clone()).unwrap_or_default();
            let first = |k: &str| all(k).first().map(|v| v.trim().to_string()).unwrap_or_default();
            match (first("type").as_str(), first("source").as_str()) {
                ("zammad-ticket", _) => {
                    let named: HashSet<String> = ["customer", "owner", "people"].into_iter().flat_map(all).filter_map(|v| parse_link(&v)).map(|(t, _)| key(&t)).collect();
                    for t in named {
                        *tickets.entry(t).or_default() += 1;
                    }
                }
                ("person", "zammad") => {
                    let own = first(OWN_CONTACT);
                    let rejected = own.eq_ignore_ascii_case(NONE);
                    let link = if rejected { None } else { parse_link(&own) };
                    let how = if link.is_some() { first(OWN_MATCH) } else { String::new() };
                    let possible = if link.is_some() || rejected { Vec::new() } else { all(OWN_POSSIBLE).iter().filter_map(|v| parse_link(v)).collect() };
                    let path = crate::vault::rel_to_string(rel);
                    let path = path.strip_suffix(".md").unwrap_or(&path).to_string();
                    let name = Some(first("name")).filter(|n| !n.is_empty()).unwrap_or_else(|| path.rsplit('/').next().unwrap_or(&path).to_string());
                    people.push((path, name, OwnOf { link, how, possible, rejected }));
                }
                _ => {}
            }
        }
        let mut views = Views::default();
        for (path, name, of) in people {
            if let Some((own, _)) = &of.link {
                let n = tickets.get(&key(&path)).copied().unwrap_or(0);
                views.also.entry(key(own)).or_default().push(Also { path: path.clone(), name, tickets: n });
            }
            views.of.insert(key(&path), of);
        }
        for list in views.also.values_mut() {
            list.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()).then(a.path.cmp(&b.path)));
        }
        views
    }

    /// The Zammad contacts of the own contact at `rel` (ZAM-066), by name.
    pub fn also(&self, rel: &Path) -> &[Also] {
        self.also.get(&key(&crate::vault::rel_to_string(rel))).map_or(&[], Vec::as_slice)
    }

    /// What the Zammad contact at `rel` says of the own contact; None for a note that is no Zammad contact.
    pub fn of(&self, rel: &Path) -> Option<&OwnOf> {
        self.of.get(&key(&crate::vault::rel_to_string(rel)))
    }

    /// The words after a contact's name in the `[[p` picker (ZAM-066): that the other record exists, or nothing.
    pub fn suffix(&self, rel: &Path) -> String {
        let also = self.also(rel);
        if !also.is_empty() {
            let tickets: usize = also.iter().map(|a| a.tickets).sum();
            return format!(" · also in Zammad ({})", tickets_text(tickets));
        }
        match self.of(rel) {
            Some(OwnOf { link: Some((_, name)), .. }) => format!(" · own contact: {name}"),
            Some(o) if !o.possible.is_empty() => " · possible own contact".into(),
            _ => String::new(),
        }
    }
}

/// The views of the vault, made again only when its index changes (`index_epoch`): the notes are looked at once per state, not once per frame.
pub fn of_vault(vault: &Vault) -> Arc<Views> {
    /// (vault uid, index epoch) and the views made for that state
    type Cached = ((u64, u64), Arc<Views>);
    static CACHE: Mutex<Option<Cached>> = Mutex::new(None);
    let state = (vault.uid, vault.index_epoch());
    let mut slot = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((s, v)) = slot.as_ref() {
        if *s == state {
            return v.clone();
        }
    }
    let views = Arc::new(Views::build(vault.notes.iter().map(|(p, n)| (p.as_path(), n.text.as_str()))));
    *slot = Some((state, views.clone()));
    views
}

/// The note looks like a contact note (`type: person`), so that the views are made for it and for no other note. The test is the one of
/// the person colours (`colour::typed_person`, PPL-004); a note of an address-book folder without the type is a person there, and gets
/// no views here, as before.
pub fn is_contact(text: &str) -> bool {
    super::colour::typed_person(text)
}

#[cfg(test)]
#[path = "contact_view_tests.rs"]
mod tests;
