//! The list of a layout-note add-on's view (EXT-119): the notes of the note family that the view's name stands for, in that family's
//! resolved folders for every account, from the vault's in-memory note index. The host index of an add-on (`extension::services::index`)
//! is fed only by a sync's `changes`, which a layout-note add-on does not send, so its view lists the notes it proposed instead.
//!
//! [`list`] is the testable part of the drawing: no file is read or scanned. A note is in the family when its front matter has all the
//! family's identity keys and it lies below one of the folders (`data/` and the folders of the other families left out, a conflict copy never,
//! EXT-099, EXT-111). The rows are cached by the state of the vault's index ([`crate::vault::Vault::tree_state`]) and by what the folders are
//! made from, and a note that did not change since the last list is not parsed again.

use super::filters::model::{declared_of, via_values, Spec};
use super::tree::item::{fields_of, Fields, Item};
use crate::addons::layout::DATA_DIR;
use crate::addons::layout_note::find::{identity_of, is_conflict_copy};
use crate::addons::layout_note::Families;
use crate::addons::path::addon_path;
use crate::extension::accounts::model::Account;
use crate::extension::services::folders::AccountFolders;
use crate::markdown::{front_matter_lines, front_matter_values};
use crate::vault::{rel_to_string, NoteIndex, Vault};
use shale_source_protocol::NoteLayout;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

/// The setting a refusal of a family folder names (ADDON-006).
const SETTING: &str = "Family folder";

/// One note of the list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    /// The note, vault-relative.
    pub rel: PathBuf,
    pub title: String,
    /// The account and the folder below the family folder (`Support · 2026/11`).
    pub subtitle: String,
    /// The note file's modified time, which orders the list.
    pub modified: Option<SystemTime>,
}

/// What a list is made from.
pub struct Scope<'a> {
    pub addon: &'a str,
    /// The families of the add-on's manifest, the main one first.
    pub families: &'a Families,
    pub folders: &'a AccountFolders,
    pub accounts: &'a [Account],
    pub addons_folder: &'a str,
}

/// The note family that the view called `view` stands for (EXT-119): the family of the same name, else, for the first item family of the
/// manifest (`item_families`), the main family; none for any other view (it keeps the list of the host index).
pub fn family_of<'a>(families: &'a Families, item_families: &[String], view: &str) -> Option<&'a NoteLayout> {
    families.get(Some(view)).ok().or_else(|| (item_families.first().map(String::as_str) == Some(view)).then(|| families.main()))
}

/// What the folders of a list were made from: when it is the same, so are the folders.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Typed {
    addons_folder: String,
    /// Per account: its id, its name, the family folder and the folders of the other families, as typed.
    accounts: Vec<(String, String, String, Vec<String>)>,
    /// What the tree reads of a note (EXT-122, EXT-124): another declaration reads the notes again.
    spec: Option<Spec>,
}

struct Memo {
    note: Arc<NoteIndex>,
    /// The identity values and the title, when the note has all the identity keys.
    found: Option<(Vec<String>, String)>,
    /// What the family's `view` reads of the note (EXT-122); the default for a family without one.
    fields: Fields,
    /// Per declared filter the target of the link that its `via` key holds (EXT-124), none for a filter without a `via`.
    links: Vec<Option<String>>,
}

/// A note that a `via` link may lead to, read once per changed note (EXT-124): its front matter when it is a note of the family.
struct Contact {
    note: Arc<NoteIndex>,
    values: Option<Vec<(String, Vec<String>)>>,
}

/// The rows of one view, kept between frames.
#[derive(Default)]
pub struct Cache {
    state: Option<((u64, u64, u64), Typed)>,
    rows: Arc<Vec<Row>>,
    /// The items of the tree (EXT-122), one per row, for a family with a `view`.
    items: Arc<Vec<Item>>,
    memo: HashMap<PathBuf, Memo>,
    /// The notes that `via` links led to (EXT-124).
    contacts: HashMap<PathBuf, Contact>,
    /// What the filters are made from: the declaration of the view and the prefixes of the layout's tag lists; the same `Arc` while it is.
    pub spec: Option<Arc<Spec>>,
    /// How many notes were parsed, for the tests: an unchanged note is not parsed again (EXT-119, EXT-122).
    pub parsed: usize,
    /// How many notes that a `via` link led to were parsed (EXT-124): a contact that did not change is not parsed again.
    pub via_parsed: usize,
    /// Counts the lists that were made again: what was built from the items is out of date when it differs.
    pub revision: u64,
}

/// One account's resolved folder and the folders its scan leaves out.
struct Place<'a> {
    account: &'a Account,
    folder: PathBuf,
    skip: Vec<PathBuf>,
}

fn name_of(a: &Account) -> &str {
    if a.name.trim().is_empty() {
        &a.id
    } else {
        a.name.trim()
    }
}

/// The title of a note: its first `# ` line after the front matter, else its file name.
fn title_of(rel: &Path, text: &str) -> String {
    let skipped = front_matter_lines(text);
    // (a version of the person's is no title: a card shows parts only, OWN-021)
    let lines: Vec<&str> = text.split('\n').collect();
    // (the markers pair whatever lies between them, a heading inside a version too; a marker without a partner: nothing can be told to be public, the title is the file name)
    let heading = crate::own::output::pairs(&lines)
        .ok()
        .and_then(|spans| lines.iter().enumerate().skip(skipped).filter(|(i, _)| !spans.iter().any(|s| s.0 <= *i && *i <= s.1)).find_map(|(_, l)| l.strip_prefix("# ")).map(|t| t.trim().to_string()).filter(|t| !t.is_empty()));
    heading.unwrap_or_else(|| rel.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default())
}

fn typed_of(scope: &Scope, layout: &NoteLayout) -> Typed {
    let accounts = scope.accounts.iter().map(|a| (a.id.clone(), name_of(a).to_string(), scope.folders.family(layout, &a.id), scope.folders.others(layout, scope.families, &a.id))).collect();
    Typed { addons_folder: scope.addons_folder.to_string(), accounts, spec: Spec::of(layout) }
}

/// The folders of every account, checked on the resolved path (ADDON-006): an account whose folder fails the check lists nothing.
fn places<'a>(root: &Path, scope: &Scope<'a>, typed: &Typed) -> Vec<Place<'a>> {
    let resolve = |t: &str| addon_path(root, &typed.addons_folder, SETTING, t).map(|p| p.into_path_buf());
    scope
        .accounts
        .iter()
        .zip(&typed.accounts)
        .filter_map(|(account, (_, _, folder, others))| match resolve(folder) {
            Ok(folder) => Some(Place { account, folder, skip: others.iter().filter_map(|o| resolve(o).ok()).collect() }),
            Err(why) => {
                tracing::warn!("the notes of {} for {} are not listed: {why}", scope.addon, account.id);
                None
            }
        })
        .collect()
}

/// Whether `rel` is a note of this place: below the folder, not in `data/` at its top, not in the folder of another family, no conflict copy.
fn holds(place: &Place, rel: &Path) -> bool {
    let Ok(inner) = rel.strip_prefix(&place.folder) else { return false };
    let in_data = inner.components().count() > 1 && inner.components().next().is_some_and(|c| c.as_os_str() == DATA_DIR);
    !in_data && !place.skip.iter().any(|s| rel.starts_with(s))
}

/// Reads the notes that the `via` links of a list lead to (EXT-124): the target is resolved the way the vault resolves a link from the
/// ticket's note, and the note is accepted only when it belongs to the family the filter names (its identity keys, below one of the family's
/// folders of an account). The front matter of a note is read once while the note stays the same.
struct Via<'a> {
    vault: &'a Vault,
    scope: &'a Scope<'a>,
    old: HashMap<PathBuf, Contact>,
    used: HashMap<PathBuf, Contact>,
    /// The folders of a family, once per list: none when the manifest has no such family.
    families: HashMap<String, Option<Vec<Place<'a>>>>,
    parsed: usize,
}

impl<'a> Via<'a> {
    fn new(vault: &'a Vault, scope: &'a Scope<'a>, old: HashMap<PathBuf, Contact>) -> Via<'a> {
        Via { vault, scope, old, used: HashMap::new(), families: HashMap::new(), parsed: 0 }
    }

    /// What the note that `target` leads to, from the note `from`, gives the filter `f` of the family `family`; nothing when the link leads to no
    /// note of that family.
    fn values(&mut self, from: &Path, target: &str, family: &str, f: &shale_source_protocol::ViewFilter) -> Vec<String> {
        let Some(path) = self.vault.resolve(target, Some(from)) else { return Vec::new() };
        if is_conflict_copy(&path) {
            return Vec::new();
        }
        let (vault, scope) = (self.vault, self.scope);
        let places = self.families.entry(family.to_string()).or_insert_with(|| {
            let layout = scope.families.get(Some(family)).ok()?;
            Some(places(&vault.root, scope, &typed_of(scope, layout)))
        });
        if !places.as_ref().is_some_and(|ps| ps.iter().any(|p| holds(p, &path))) {
            return Vec::new();
        }
        let Some(note) = self.vault.notes.get(&path) else { return Vec::new() };
        if !self.used.contains_key(&path) {
            let kept = self.old.remove(&path).filter(|c| Arc::ptr_eq(&c.note, note));
            let contact = kept.unwrap_or_else(|| {
                self.parsed += 1;
                let values = front_matter_values(&note.text);
                let belongs = scope.families.get(Some(family)).ok().is_some_and(|l| identity_of(l, &values).is_some());
                Contact { note: Arc::clone(note), values: belongs.then_some(values) }
            });
            self.used.insert(path.clone(), contact);
        }
        self.used.get(&path).and_then(|c| c.values.as_ref()).map(|v| via_values(f, v)).unwrap_or_default()
    }

    fn finish(self) -> HashMap<PathBuf, Contact> {
        self.used
    }
}

/// Where the notes of one family are: the folder of an account, checked on the resolved path, and the folders its scan leaves out.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Folder {
    folder: PathBuf,
    skip: Vec<PathBuf>,
}

/// The notes that the search of a layout-note add-on looks at (EXT-282): for every family of the add-on, the folders of every account.
/// The search worker holds no settings, so the window makes this once per frame and hands it to the add-on's search source.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct NoteScope {
    families: Vec<(NoteLayout, Vec<Folder>)>,
}

impl crate::search_sources::NoteFilter for NoteScope {
    fn is_empty(&self) -> bool {
        NoteScope::is_empty(self)
    }

    fn admits(&self, rel: &Path, text: &str) -> bool {
        NoteScope::admits(self, rel, text)
    }
}

impl NoteScope {
    /// Whether the note `rel` with this `text` is a note of the add-on: below a folder of a family (not in `data/`, not in the folder of
    /// another family, no conflict copy) and with all the identity keys of that family in its front matter (as EXT-119 lists it).
    pub fn admits(&self, rel: &Path, text: &str) -> bool {
        if is_conflict_copy(rel) {
            return false;
        }
        let mut values = None;
        self.families.iter().any(|(layout, folders)| {
            let place_holds = |f: &Folder| {
                let Ok(inner) = rel.strip_prefix(&f.folder) else { return false };
                let in_data = inner.components().count() > 1 && inner.components().next().is_some_and(|c| c.as_os_str() == DATA_DIR);
                !in_data && !f.skip.iter().any(|s| rel.starts_with(s))
            };
            folders.iter().any(place_holds) && identity_of(layout, values.get_or_insert_with(|| front_matter_values(text))).is_some()
        })
    }

    /// Whether no folder is known (the add-on has no account, or every folder was refused): nothing is searched then.
    pub fn is_empty(&self) -> bool {
        self.families.iter().all(|(_, folders)| folders.is_empty())
    }
}

/// What [`search_scope`] is made from, as text without a read of the disk: the same while the vault, the addons folder and the folders as the
/// settings name them are (EXT-282), so the window makes the scope again only when this changes.
pub fn search_key(root: &Path, scope: &Scope) -> String {
    let typed: Vec<_> = scope
        .families
        .names()
        .into_iter()
        .filter_map(|name| scope.families.get(Some(name)).ok())
        .map(|layout| {
            let t = typed_of(scope, layout);
            (t.addons_folder, t.accounts)
        })
        .collect();
    format!("{:?}", (root, typed))
}

/// The scope of the search of the add-on `scope` describes (EXT-282): every family it declares, in the resolved folders of every account.
pub fn search_scope(root: &Path, scope: &Scope) -> NoteScope {
    let families = scope
        .families
        .names()
        .into_iter()
        .filter_map(|name| scope.families.get(Some(name)).ok())
        .map(|layout| {
            let folders = places(root, scope, &typed_of(scope, layout)).into_iter().map(|p| Folder { folder: p.folder, skip: p.skip }).collect();
            (layout.clone(), folders)
        })
        .collect();
    NoteScope { families }
}

/// The rows of the family `layout`, newest first (EXT-119). Read from the vault's index only; the cache holds them while the index and what
/// the folders are made from stay as they were.
pub fn list(cache: &mut Cache, vault: &Vault, scope: &Scope, layout: &NoteLayout) -> Arc<Vec<Row>> {
    let state = (vault.tree_state(), typed_of(scope, layout));
    if cache.state.as_ref() == Some(&state) {
        return Arc::clone(&cache.rows);
    }
    let places = places(&vault.root, scope, &state.1);
    if cache.state.as_ref().is_some_and(|(_, t)| t.spec != state.1.spec) {
        cache.memo.clear();
        cache.contacts.clear();
    }
    if cache.spec.as_deref() != state.1.spec.as_ref() {
        cache.spec = state.1.spec.clone().map(Arc::new);
    }
    let mut via = Via::new(vault, scope, std::mem::take(&mut cache.contacts));
    let mut memo: HashMap<PathBuf, Memo> = HashMap::new();
    let mut rows = Vec::new();
    let mut items = Vec::new();
    for (rel, note) in &vault.notes {
        if is_conflict_copy(rel) {
            continue;
        }
        let here: Vec<&Place> = places.iter().filter(|p| holds(p, rel)).collect();
        if here.is_empty() {
            continue;
        }
        let kept = cache.memo.remove(rel).filter(|m| Arc::ptr_eq(&m.note, note));
        let known = kept.unwrap_or_else(|| {
            cache.parsed += 1;
            let values = front_matter_values(&note.text);
            let found = identity_of(layout, &values).map(|id| (id, title_of(rel, &note.text)));
            let (fields, links) = match (&found, &state.1.spec) {
                (Some(_), Some(spec)) => {
                    let (declared, links) = declared_of(spec, &values);
                    (Fields { declared, source_url: spec.source_url_key.as_deref().and_then(|k| super::source_link::address_in(&values, k)), ..fields_of(&spec.view, &values) }, links)
                }
                _ => (Fields::default(), Vec::new()),
            };
            Memo { note: Arc::clone(note), found, fields, links }
        });
        if let Some((identity, title)) = &known.found {
            // the account the note names, else the first one whose folder it lies in
            let named = if layout.identity_keys.len() > 1 { identity.first() } else { None };
            let place = here.iter().find(|p| Some(&p.account.id) == named).or(here.first()).copied();
            if let Some(place) = place {
                let below = rel.parent().and_then(|d| d.strip_prefix(&place.folder).ok()).map(rel_to_string).unwrap_or_default();
                let subtitle = if below.is_empty() { name_of(place.account).to_string() } else { format!("{} · {below}", name_of(place.account)) };
                let modified = vault.file(rel).and_then(|f| f.modified);
                if let Some(spec) = &state.1.spec {
                    let mut fields = known.fields.clone();
                    for (i, f) in spec.filters().iter().enumerate() {
                        if let (Some(v), Some(Some(target))) = (&f.via, known.links.get(i)) {
                            fields.declared[i] = via.values(rel, target, &v.family, f);
                        }
                    }
                    items.push(Item { rel: rel.clone(), title: title.clone(), account_id: place.account.id.clone(), account: name_of(place.account).to_string(), fields, modified });
                }
                rows.push(Row { rel: rel.clone(), title: title.clone(), subtitle, modified });
            }
        }
        memo.insert(rel.clone(), known);
    }
    rows.sort_by(|a, b| b.modified.cmp(&a.modified).then_with(|| a.title.cmp(&b.title)).then_with(|| a.rel.cmp(&b.rel)));
    cache.memo = memo;
    cache.via_parsed += via.parsed;
    cache.contacts = via.finish();
    cache.rows = Arc::new(rows);
    cache.items = Arc::new(items);
    cache.revision += 1;
    cache.state = Some(state);
    Arc::clone(&cache.rows)
}

/// The items of the tree of a family with a `view` (EXT-122), made with the rows by [`list`] and kept with them: no file is read and no
/// unchanged note is parsed again. The revision says when they were made again.
pub fn items(cache: &mut Cache, vault: &Vault, scope: &Scope, layout: &NoteLayout) -> (Arc<Vec<Item>>, u64) {
    list(cache, vault, scope, layout);
    (Arc::clone(&cache.items), cache.revision)
}

/// The rows whose title has `words` in it, in any case (`words` is lower case already); at most `limit`.
pub fn filtered(rows: &[Row], words: &str, limit: usize) -> Vec<Row> {
    rows.iter().filter(|r| words.is_empty() || r.title.to_lowercase().contains(words)).take(limit).cloned().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::addons::layout_note::zammad_fixture::{contact_item, item};
    use crate::addons::layout_note::{contact_layout, zammad_layout};
    use crate::extension::services::propose::{Grant, Propose};
    use serde_json::{json, Map};
    use shale_source_protocol::KeyValue;
    use std::time::Duration;

    fn account(id: &str, name: &str, folder: &str) -> Account {
        Account { id: id.into(), name: name.into(), url: String::new(), folder: folder.into(), sync_on_start: true, sync_hours: 1, values: Map::new() }
    }

    fn families() -> Families {
        Families::new(vec![zammad_layout(), contact_layout()]).unwrap()
    }

    /// The ticket `id` of `account` as the add-on proposes it.
    fn ticket(account: &str, id: u64, title: &str) -> serde_json::Value {
        let mut p = item(id, title);
        p.keys.iter_mut().find(|k| k.key == "zammad-account").unwrap().value = KeyValue::Text(account.to_string());
        json!({"account": account, "id": id.to_string(), "layout": p})
    }

    fn list_of(cache: &mut Cache, vault: &Vault, folders: &AccountFolders, accounts: &[Account]) -> Vec<Row> {
        let fam = families();
        let scope = Scope { addon: "zammad", families: &fam, folders, accounts, addons_folder: "addons" };
        list(cache, vault, &scope, fam.main()).to_vec()
    }

    fn titles(rows: &[Row]) -> Vec<&str> {
        rows.iter().map(|r| r.title.as_str()).collect()
    }

    /// A note written by hand: the front matter names the ticket, the `# ` line its title; its modified time is `age` seconds ago.
    fn write_note(dir: &Path, rel: &str, account: &str, id: u64, title: &str, age: u64) -> PathBuf {
        let path = dir.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, format!("---\nzammad-account: {account}\nzammad-id: {id}\n---\n# {title}\n")).unwrap();
        let file = std::fs::File::options().write(true).open(&path).unwrap();
        file.set_modified(SystemTime::now() - Duration::from_secs(age)).unwrap();
        PathBuf::from(rel)
    }

    // spec: OWN-021
    #[test]
    fn own_021_a_card_shows_no_block_text() {
        let text = "---\nzammad-id: 1\n---\n\n<!-- shale: mine -->\nSECRET above\n<!-- /shale: mine -->\n\n# The ticket\n\ntext\n";
        assert_eq!(title_of(Path::new("T.md"), text), "The ticket");
        let only_block = "---\nzammad-id: 1\n---\n<!-- shale: mine -->\n# SECRET\n<!-- /shale: mine -->\n";
        assert_eq!(title_of(Path::new("T.md"), only_block), "T", "the heading of a block is no title");
    }

    // spec: EXT-119
    #[test]
    fn ext_119_the_view_of_a_layout_add_on_lists_the_notes_of_the_family_folders_of_every_account_after_a_sync() {
        let d = test_dir::TestDir::new("ext-119-list");
        let mut v = Vault::open(&d).unwrap();
        let folders = AccountFolders::new("Zammad");
        folders.set(HashMap::from([("Home".to_string(), "Zammad-Home".to_string())]));
        let propose = Propose::with_families("zammad", Arc::clone(&folders), vec![zammad_layout(), contact_layout()], None, 1000).unwrap();
        propose.set_grant(crate::extension::services::propose::Grant { folders: vec!["addons".to_string()] });
        propose.propose(&ticket("Work", 7, "Printer")).unwrap();
        propose.propose(&ticket("Home", 8, "Scanner")).unwrap();
        propose.propose(&json!({"account": "Work", "id": "7", "family": "contact", "layout": contact_item(7, "Julia Agent", &[])})).unwrap();
        propose.apply(&mut v, "addons");
        let accounts = [account("Work", "Support", ""), account("Home", "Private", "Zammad-Home")];
        let rows = list_of(&mut Cache::default(), &v, &folders, &accounts);
        let mut got = titles(&rows);
        got.sort_unstable();
        assert_eq!(got, ["Printer", "Scanner"], "the notes of both accounts, and no contact: {rows:?}");
        let by = |t: &str| rows.iter().find(|r| r.title == t).unwrap();
        assert!(by("Printer").subtitle.starts_with("Support · ") && by("Scanner").subtitle.starts_with("Private · "), "{rows:?}");
    }

    // spec: EXT-119
    #[test]
    fn ext_119_the_list_is_the_same_after_the_vault_is_opened_again() {
        let d = test_dir::TestDir::new("ext-119-reopen");
        let folders = AccountFolders::new("Zammad");
        let accounts = [account("Work", "Support", "")];
        let before = {
            let mut v = Vault::open(&d).unwrap();
            let propose = Propose::with_layout("zammad", "Zammad", zammad_layout(), None, 1000).unwrap();
            propose.set_grant(Grant { folders: vec!["addons".to_string()] });
            propose.propose(&ticket("Work", 7, "Printer")).unwrap();
            propose.propose(&ticket("Work", 9, "Lunch order")).unwrap();
            propose.apply(&mut v, "addons");
            v.rescan();
            list_of(&mut Cache::default(), &v, &folders, &accounts)
        };
        assert_eq!(before.len(), 2, "{before:?}");
        let v = Vault::open(&d).unwrap();
        assert_eq!(list_of(&mut Cache::default(), &v, &folders, &accounts), before);
    }

    // spec: EXT-282
    #[test]
    fn ext_282_the_scope_of_the_search_admits_the_notes_of_the_family_folders_of_every_account_only() {
        let d = test_dir::TestDir::new("ext-281-scope");
        let folders = AccountFolders::new("Zammad");
        folders.set(HashMap::from([("Home".to_string(), "Zammad-Home".to_string())]));
        let fam = families();
        let accounts = [account("Work", "Support", ""), account("Home", "Private", "Zammad-Home")];
        let scope = search_scope(&d, &Scope { addon: "zammad", families: &fam, folders: &folders, accounts: &accounts, addons_folder: "addons" });
        assert!(!scope.is_empty());
        let ticket = "---\nzammad-account: Work\nzammad-id: 7\n---\n# T\n";
        let at = |rel: &str, text: &str| scope.admits(&Path::new("addons").join(rel), text);
        assert!(at("Zammad/2026/10/a.md", ticket), "an account's folder");
        assert!(at("Zammad-Home/2026/10/b.md", ticket), "the folder of the other account");
        assert!(!at("Zammad/2026/10/c.md", "# no front matter\n"), "no identity keys");
        assert!(!at("Zammad/data/d.md", ticket), "data/ is no note of the family");
        assert!(!at("Elsewhere/e.md", ticket), "outside the family folders");
        assert!(!scope.admits(Path::new("Zammad/f.md"), ticket), "not below the addons folder");
        let none = search_scope(&d, &Scope { accounts: &[], addon: "zammad", families: &fam, folders: &folders, addons_folder: "addons" });
        assert!(none.is_empty() && !none.admits(&Path::new("addons").join("Zammad/a.md"), ticket), "an add-on without an account searches no note");
        let key = |accounts: &[Account]| search_key(&d, &Scope { accounts, addon: "zammad", families: &fam, folders: &folders, addons_folder: "addons" });
        assert_eq!(key(&accounts), key(&accounts));
        assert_ne!(key(&accounts), key(&accounts[..1]), "another account is another key");
    }

    // spec: EXT-119
    #[test]
    fn ext_119_the_view_name_stands_for_the_family_of_the_same_name_else_the_main_family_of_the_first_item_family() {
        let fam = families();
        let items = |names: &[&str]| names.iter().map(|n| n.to_string()).collect::<Vec<_>>();
        let name = |view: &str, items: &[String]| family_of(&fam, items, view).map(|l| l.family_name().to_string());
        // Zammad: the item family `ticket` is the main note family `default`; `contact` has a note family of its own
        assert_eq!(name("ticket", &items(&["ticket"])), Some("default".into()));
        assert_eq!(name("contact", &items(&["ticket"])), Some("contact".into()), "a note family of the same name wins");
        assert_eq!(name("contact", &items(&["contact", "ticket"])), Some("contact".into()));
        // any other item family keeps the list of the host index
        assert_eq!(name("ticket", &items(&["message", "ticket"])), None, "only the first item family stands for the main one");
        assert_eq!(name("message", &items(&["message", "ticket"])), Some("default".into()));
        assert_eq!(name("hologram", &items(&["ticket"])), None);
        assert_eq!(name("ticket", &[]), None);
    }

    // spec: EXT-119
    #[test]
    fn ext_119_rows_are_newest_first_by_the_modified_time() {
        let d = test_dir::TestDir::new("ext-119-order");
        let a = write_note(&d, "addons/Zammad/2026/10/a.md", "Work", 1, "Old", 5000);
        let b = write_note(&d, "addons/Zammad/2026/10/b.md", "Work", 2, "New", 10);
        let c = write_note(&d, "addons/Zammad/2026/11/c.md", "Work", 3, "Middle", 900);
        let v = Vault::open(&d).unwrap();
        let rows = list_of(&mut Cache::default(), &v, &AccountFolders::new("Zammad"), &[account("Work", "Support", "")]);
        assert_eq!(rows.iter().map(|r| r.rel.clone()).collect::<Vec<_>>(), [b, c, a], "newest first by the file's time, not by the path");
        // the same time: by title, then by path
        let time = SystemTime::now();
        let row = |title: &str, rel: &str| Row { rel: rel.into(), title: title.into(), subtitle: String::new(), modified: Some(time) };
        let mut tied = [row("B", "1.md"), row("A", "9.md"), row("A", "2.md")];
        tied.sort_by(|a, b| b.modified.cmp(&a.modified).then_with(|| a.title.cmp(&b.title)).then_with(|| a.rel.cmp(&b.rel)));
        assert_eq!(tied.iter().map(|r| r.rel.to_str().unwrap()).collect::<Vec<_>>(), ["2.md", "9.md", "1.md"]);
    }

    // spec: EXT-119
    #[test]
    fn ext_119_a_row_has_the_note_title_and_the_account_and_folder_as_subtitle() {
        let d = test_dir::TestDir::new("ext-119-subtitle");
        write_note(&d, "addons/Zammad/2026/11/one.md", "Work", 1, "Printer broken", 10);
        write_note(&d, "addons/Zammad/top.md", "Work", 2, "On top", 20);
        std::fs::write(d.join("addons/Zammad/2026/11/plain.md"), "---\nzammad-account: Work\nzammad-id: 3\n---\nno title line\n").unwrap();
        std::fs::write(d.join("addons/Zammad/2026/11/other.md"), "---\ntitle: nothing\n---\n# Not a ticket\n").unwrap();
        let v = Vault::open(&d).unwrap();
        let rows = list_of(&mut Cache::default(), &v, &AccountFolders::new("Zammad"), &[account("Work", "Support", "")]);
        let row = |t: &str| rows.iter().find(|r| r.title == t).unwrap_or_else(|| panic!("{t}: {rows:?}"));
        assert_eq!(row("Printer broken").subtitle, "Support · 2026/11");
        assert_eq!(row("On top").subtitle, "Support", "a note right in the family folder has the account only");
        assert_eq!(row("plain").subtitle, "Support · 2026/11", "no title line: the file name");
        assert!(rows.iter().all(|r| r.title != "Not a ticket"), "a note without the identity keys is not in the family");
        // an account with no name is shown by its id
        let rows = list_of(&mut Cache::default(), &v, &AccountFolders::new("Zammad"), &[account("Work", " ", "")]);
        assert_eq!(rows.iter().find(|r| r.title == "On top").unwrap().subtitle, "Work");
    }

    // spec: EXT-119
    #[test]
    fn ext_119_the_filter_filters_by_title() {
        let rows: Vec<Row> = ["Printer broken", "Lunch order", "PRINTER queue"].iter().map(|t| Row { rel: PathBuf::from(format!("{t}.md")), title: t.to_string(), subtitle: "Support".into(), modified: None }).collect();
        assert_eq!(filtered(&rows, "", 10).len(), 3);
        assert_eq!(titles(&filtered(&rows, "printer", 10)), ["Printer broken", "PRINTER queue"], "any case");
        assert!(filtered(&rows, "support", 10).is_empty(), "the title only, not the subtitle");
        assert_eq!(filtered(&rows, "", 2).len(), 2, "cut at the limit");
    }

    // spec: EXT-119, EXT-099, EXT-111
    #[test]
    fn ext_119_the_folders_of_other_families_and_data_are_left_out_and_a_conflict_copy_is_not_listed() {
        let d = test_dir::TestDir::new("ext-119-skipped");
        write_note(&d, "addons/Zammad/2026/10/t.md", "Work", 1, "Ticket", 10);
        write_note(&d, "addons/Zammad/data/2026/10/in-data.md", "Work", 2, "In data", 10);
        write_note(&d, "addons/Zammad/2026/10/t (my edit 2026-10-20 0930).md", "Work", 1, "Copy", 10);
        // the folder of another family below the account's folder: its notes are no tickets, whatever their front matter says
        write_note(&d, "addons/Zammad/People/p.md", "Work", 3, "Of a person", 10);
        let mut people = contact_layout();
        people.folder = None;
        people.subfolder = Some("People".into());
        let fam = Families::new(vec![zammad_layout(), people]).unwrap();
        let v = Vault::open(&d).unwrap();
        let folders = AccountFolders::new("Zammad");
        let accounts = [account("Work", "Support", "")];
        let scope = Scope { addon: "zammad", families: &fam, folders: &folders, accounts: &accounts, addons_folder: "addons" };
        assert_eq!(titles(&list(&mut Cache::default(), &v, &scope, fam.main())), ["Ticket"]);
        // a folder that fails the check lists nothing
        let broken = AccountFolders::new("Zammad");
        broken.set(HashMap::from([("Work".to_string(), "../out".to_string())]));
        let scope = Scope { folders: &broken, ..scope };
        assert!(list(&mut Cache::default(), &v, &scope, fam.main()).is_empty());
    }

    // spec: EXT-119
    #[test]
    fn ext_119_no_file_is_read_while_the_list_is_drawn() {
        let d = test_dir::TestDir::new("ext-119-cache");
        let path = write_note(&d, "addons/Zammad/2026/10/a.md", "Work", 1, "Printer", 10);
        let mut v = Vault::open(&d).unwrap();
        let folders = AccountFolders::new("Zammad");
        let accounts = [account("Work", "Support", "")];
        let fam = families();
        let scope = Scope { addon: "zammad", families: &fam, folders: &folders, accounts: &accounts, addons_folder: "addons" };
        let mut cache = Cache::default();
        let first = list(&mut cache, &v, &scope, fam.main());
        // the files are gone from the disk and no scan has run: the list comes from the index, and the same rows are handed out
        std::fs::remove_dir_all(d.join("addons")).unwrap();
        let again = list(&mut cache, &v, &scope, fam.main());
        assert!(Arc::ptr_eq(&first, &again) && titles(&again) == ["Printer"]);
        // a note that changed is read again, one that did not keeps what was parsed
        write_note(&d, "addons/Zammad/2026/10/b.md", "Work", 2, "Scanner", 5);
        std::fs::write(d.join(&path), "---\nzammad-account: Work\nzammad-id: 1\n---\n# Printer renamed\n").unwrap();
        v.rescan();
        let after = list(&mut cache, &v, &scope, fam.main());
        let mut got = titles(&after);
        got.sort_unstable();
        assert_eq!(got, ["Printer renamed", "Scanner"]);
        let kept = Arc::clone(&v.notes[&path]);
        assert!(Arc::ptr_eq(&cache.memo[&path].note, &kept), "the memo holds the note of the index");
    }
}
