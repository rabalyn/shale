//! What a group note is and who is in it (PPL-039), and the index of the groups of every person (PPL-040).

use crate::i18n::{tr, tr_args};
use crate::markdown;
use crate::people::books::{in_books, prefixes};
use crate::property_doc::{Holds, Property};
use crate::vault::{name_key, rel_to_string, Vault};
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// The value of `type` that makes a note a group.
const GROUP_TYPE: &str = "group";
/// The front matter key that lists the members.
const MEMBERS: &str = "members";

/// Is this the text of a group note (PPL-039): `type: group`, or a `members` key. The one function that decides it; whether the
/// note is in an address book is the caller's question ([`is_group_note`]).
pub fn is_group(text: &str) -> bool {
    if !text.starts_with("---") {
        return false;
    }
    markdown::front_matter_values(text).iter().any(|(k, v)| k == MEMBERS || (k == "type" && v.first().is_some_and(|t| t.trim().eq_ignore_ascii_case(GROUP_TYPE))))
}

/// One member as the group note writes it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Written {
    /// the target of the link, or the name of an entry that is no link
    pub target: String,
    /// the name written beside the target (`Anna` of `[[261212_Anna|Anna]]`)
    pub alias: Option<String>,
}

/// The members as written in the `members` list of a group note, in the order written (PPL-039). An entry that is a row of links
/// (`"[[Anna]], [[Ben]]"`) is each of them, an entry that is no link is the name it is, and an empty entry is left out.
pub fn members_written(text: &str) -> Vec<Written> {
    let values = markdown::front_matter_values(text);
    let Some((_, list)) = values.iter().find(|(k, _)| k == MEMBERS) else { return vec![] };
    list.iter().flat_map(|v| markdown::link_row(v).unwrap_or_else(|| vec![v.as_str()])).filter_map(written).collect()
}

fn written(entry: &str) -> Option<Written> {
    match markdown::find_links(entry).into_iter().find(|l| !l.embed) {
        Some(l) => Some(Written { target: l.target, alias: l.alias }),
        None => Some(entry.trim()).filter(|n| !n.is_empty()).map(|n| Written { target: n.to_string(), alias: None }),
    }
}

/// The target of each member of [`members_written`].
pub fn member_targets(text: &str) -> Vec<String> {
    members_written(text).into_iter().map(|w| w.target).collect()
}

/// The members of the group note `group` (written `text`) as person notes with the name written for each, each person once and in the order
/// written, and the names of the members that no person note answers to (PPL-071).
pub fn found_members(vault: &Vault, books: &[String], group: &Path, text: &str) -> (Vec<(PathBuf, Option<String>)>, Vec<String>) {
    let (mut found, mut missing): (Vec<(PathBuf, Option<String>)>, Vec<String>) = (vec![], vec![]);
    for member in members_written(text) {
        match vault.resolve(&member.target, Some(group)).filter(|r| is_person_note(vault, books, r)) {
            Some(rel) if found.iter().all(|(had, _)| *had != rel) => found.push((rel, member.alias)),
            Some(_) => {}
            None => {
                let name = member.alias.unwrap_or(member.target);
                if !missing.contains(&name) {
                    missing.push(name);
                }
            }
        }
    }
    (found, missing)
}

/// The link to the person `person` as the note `from` writes it, shown with the name the group note `group` gives them (PPL-072).
pub fn member_link(vault: &Vault, person: &Path, alias: Option<&str>, from: Option<&Path>) -> Option<String> {
    let link = crate::file_drag::links::link_for(vault, person, from)?;
    Some(match alias {
        None => link,
        Some(alias) => match link.strip_suffix("]]") {
            Some(open) => format!("{open}|{alias}]]"),
            None => link.split_once("](").map_or_else(|| link.clone(), |(_, target)| format!("[{alias}]({target}")),
        },
    })
}

/// The name the group note `group` writes beside its member `person`.
pub fn alias_of(vault: &Vault, books: &[String], group: &Path, person: &Path) -> Option<String> {
    let text = &vault.notes.get(group)?.text;
    found_members(vault, books, group, text).0.into_iter().find(|(p, _)| p == person).and_then(|(_, alias)| alias)
}

/// The target of the first link written in a `members` entry (`[[Anna]]`, `[[People/Anna|Anna B.]]`).
pub(super) fn link_target(entry: &str) -> Option<String> {
    markdown::find_links(entry).into_iter().find(|l| !l.embed).map(|l| l.target)
}

/// A conflict copy of a note that is there: no second person or group (SYNC-133), so matching, completion and group lists leave it out. A copy whose original
/// is gone is a note like any other.
pub fn is_second_copy(vault: &Vault, rel: &Path) -> bool {
    vault.conflict_of(rel).is_some_and(|c| c.original.is_some())
}

/// Is the note `rel` a group note: in one of the address books `books` and a group by its text in the index (PPL-039).
pub fn is_group_note(vault: &Vault, books: &[String], rel: &Path) -> bool {
    in_books(rel, books) && !is_second_copy(vault, rel) && vault.notes.get(rel).is_some_and(|n| is_group(&n.text))
}

/// Every group note of the address books `books` with the label it is shown with wherever a person picks one (PPL-041): its name; beside a
/// name that two groups have, the name of its address book (`named`: folder and name of each book, `VaultSettings::book_names`); and where
/// that is still the same, its path in the vault. No two have one label. Sorted by name, then path.
pub fn labelled(vault: &Vault, books: &[String], named: &[(String, String)]) -> Vec<(PathBuf, String)> {
    let stem = |p: &Path| p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let mut groups: Vec<PathBuf> = vault.notes.keys().filter(|rel| is_group_note(vault, books, rel)).cloned().collect();
    groups.sort_by_cached_key(|g| (name_key(&stem(g)), g.clone()));
    let names = counted(groups.iter().map(|g| stem(g)));
    let shared = |g: &Path| names.get(&name_key(&stem(g))).is_some_and(|n| *n > 1);
    let beside = |g: &Path, of: &str| tr_args("group-label-of", &[("name", stem(g).as_str()), ("of", of)]);
    let by_path = |g: &Path| beside(g, &rel_to_string(g));
    let first: Vec<String> = groups.iter().map(|g| if shared(g) { book_name(g, named).map_or_else(|| by_path(g), |book| beside(g, book)) } else { stem(g) }).collect();
    let labels = counted(first.iter().cloned());
    let settled: Vec<String> = groups.iter().zip(first).map(|(g, label)| if shared(g) && labels.get(&name_key(&label)).is_some_and(|n| *n > 1) { by_path(g) } else { label }).collect();
    groups.into_iter().zip(settled).collect()
}

/// How often each of `names` is there, by [`name_key`].
fn counted(names: impl Iterator<Item = String>) -> HashMap<String, usize> {
    let mut counted = HashMap::new();
    for name in names {
        *counted.entry(name_key(&name)).or_insert(0) += 1;
    }
    counted
}

/// The name of the address book the note `rel` is in; of two nested books the inner one.
pub fn book_name<'a>(rel: &Path, named: &'a [(String, String)]) -> Option<&'a str> {
    let inside = named.iter().filter(|(folder, _)| in_books(rel, std::slice::from_ref(folder)));
    inside.max_by_key(|(folder, _)| prefixes(std::slice::from_ref(folder)).first().map_or(0, String::len)).map(|(_, name)| name.as_str())
}

/// Is the note `rel` a person: a note of an address book that is no group.
pub fn is_person_note(vault: &Vault, books: &[String], rel: &Path) -> bool {
    in_books(rel, books) && !is_second_copy(vault, rel) && vault.notes.get(rel).is_some_and(|n| !is_group(&n.text))
}

/// The person notes the members of the group note `group` (written `text`) resolve to, in the order written, each once; an entry
/// that resolves to no person note is ignored (PPL-039).
pub fn person_notes(vault: &Vault, books: &[String], group: &Path, text: &str) -> Vec<PathBuf> {
    found_members(vault, books, group, text).0.into_iter().map(|(rel, _)| rel).collect()
}

/// The person note the member written as `target` in the group note `group` resolves to; none for a note that was anonymized (ZAM-048), of which
/// nothing is to be kept.
pub fn member_person(vault: &Vault, books: &[String], group: &Path, target: &str) -> Option<PathBuf> {
    let rel = vault.resolve(target, Some(group)).filter(|r| is_person_note(vault, books, r))?;
    let anonymized = vault.notes.get(&rel).is_some_and(|n| n.text.contains("-anonymized") && markdown::front_matter_values(&n.text).iter().any(|(k, _)| k.ends_with("-anonymized")));
    (!anonymized).then_some(rel)
}

/// The groups of the vault and their people, for the card of a person (PPL-040) and for the update after a change of a person.
#[derive(Debug, Default)]
pub struct Index {
    /// every group note with its people, in path order
    members: BTreeMap<PathBuf, Vec<PathBuf>>,
    of: HashMap<PathBuf, Vec<PathBuf>>,
}

impl Index {
    /// The groups among the notes of the address books `books`, read from the notes of the index (no file is read).
    pub fn build(vault: &Vault, books: &[String]) -> Index {
        let mut index = Index::default();
        for (rel, n) in vault.notes.iter().filter(|(rel, _)| in_books(rel, books) && !is_second_copy(vault, rel)) {
            if is_group(&n.text) {
                index.members.insert(rel.clone(), person_notes(vault, books, rel, &n.text));
            }
        }
        for (group, people) in &index.members {
            for p in people {
                index.of.entry(p.clone()).or_default().push(group.clone());
            }
        }
        let by_name = |p: &PathBuf| p.file_stem().map(|s| name_key(&s.to_string_lossy())).unwrap_or_default();
        for list in index.of.values_mut() {
            list.sort_by_cached_key(|g| (by_name(g), g.clone()));
        }
        index
    }

    /// The group notes whose members include `person`, sorted by name (PPL-040).
    pub fn groups_of(&self, person: &Path) -> &[PathBuf] {
        self.of.get(person).map_or(&[], Vec::as_slice)
    }
}

thread_local! {
    /// The address books of the open vault, as the window says each frame ([`set_books`]), for the views that have no settings at hand.
    static BOOKS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

/// The window tells the address books of the open vault (`VaultSettings::book_folders`): the card of a person is drawn far from the settings.
pub fn set_books(books: &[String]) {
    BOOKS.with_borrow_mut(|b| {
        if b.as_slice() != books {
            *b = books.to_vec();
        }
    });
}

/// The index of the vault, made again only when its index changes (`index_epoch`) or the address books do: the notes are looked at once per
/// state, not once per frame (PPL-040).
pub fn of_vault(vault: &Vault) -> Arc<Index> {
    /// (vault uid, index epoch, books) and the index made for that state
    type Cached = ((u64, u64, Vec<String>), Arc<Index>);
    static CACHE: Mutex<Option<Cached>> = Mutex::new(None);
    let books = BOOKS.with_borrow(Clone::clone);
    let state = (vault.uid, vault.index_epoch(), books);
    let mut slot = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((s, v)) = slot.as_ref() {
        if *s == state {
            return v.clone();
        }
    }
    let index = Arc::new(Index::build(vault, &state.2));
    *slot = Some((state, index.clone()));
    index
}

/// The properties of a note read here (EDIT-485).
pub const PROPERTIES: &[Property] = &[Property::new("members", || tr("property-members")).holds(Holds::People).fits(&["group"])];
