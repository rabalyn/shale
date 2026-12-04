//! The retention of the Zammad tickets (ZAM-046 to ZAM-049, USE-029): optional, off by default, set in the global
//! `caches` settings like every other cache (USE-020) and run by the scheduled cleanup (USE-023). **The only code of
//! the Zammad module that removes or rewrites a note** (ZAM-036): a ticket note older than the limit goes to the
//! vault's trash with its files (delete, ZAM-047) or stays as a skeleton without the people (anonymize, ZAM-048);
//! the sync leaves both alone (ZAM-049: a ticket older than the horizon is not fetched). A file of the ticket that
//! another note still links to is never trashed: it moves to `addons/shared/` ([`crate::addons::shared`], ZAM-119,
//! ZAM-120, ADR-0063 §6 and §7), and this file and `addons/shared.rs` are the only code of a source that moves or trashes
//! a file (ZAM-122, ADDON-034).
//!
//! The ticket's age is its `updated` date. The ids of deleted tickets are kept on this computer (`<state>.retired.json`
//! next to the sync state of the account) so that no run fetches them again.

use super::account::ZammadAccountEntry;
use super::attachments;
use super::client::{iso_utc, parse_iso_utc};
use super::note;
use super::state;
use super::sync::{notes_below, HEADER_BYTES, MY_EDIT};
use crate::config::{CacheRetention, ZammadAction};
use crate::data_usage::Freed;
use crate::source_folders::Source;
use crate::time;
use crate::vault_state::{VaultSettings, Versioned};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeSet;
use std::io::Read as _;
use std::path::{Path, PathBuf};

/// The front matter key that marks an anonymized note: the sync never fetches or rewrites it again (ZAM-048).
pub(crate) const ANONYMIZED: &str = "zammad-anonymized";
/// The name of the file in `.shale/` that holds the vault-local salt of the pseudonyms.
const SALT_FILE: &str = "zammad-salt";
/// The fence of the metadata block of an article (ZAM-051).
const FENCE: &str = "```zammad-article";

/// One Zammad account and the vault folder of its notes (below the addons folder): where the retention looks.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Place {
    pub account: String,
    pub folder: String,
    /// the folder of the contacts book of the vault, below the addons folder, vault-relative; empty: none, or its
    /// folder is refused (the contacts come with the tickets, ZAM-046, ZAM-048)
    pub contacts: String,
}

/// The accounts of the settings with their folders below the addons folder of the vault at `root`, checked now on the
/// resolved path (`addons::source_path`, ZAM-001, ADDON-006): an account whose folder is refused is left out, so the
/// retention and the count never touch a folder that leaves the addons folder.
pub fn places(root: &Path, settings: &VaultSettings, accounts: &[ZammadAccountEntry]) -> Vec<Place> {
    accounts
        .iter()
        .filter_map(|e| {
            let folder = crate::addons::source_path(root, settings, Source::ZammadTickets, &e.account.folder).ok()?;
            // (the contacts book: checked on the resolved path too; a refused folder is left out, nothing is touched there)
            let (book, _) = super::sync::contacts_folder(settings);
            let contacts = crate::addons::source_path(root, settings, Source::ZammadContacts, &book).map(|p| crate::vault::rel_to_string(p.as_path())).unwrap_or_default();
            Some(Place { account: e.account.name.clone(), folder: crate::vault::rel_to_string(folder.as_path()), contacts })
        })
        .collect()
}

/// `months` calendar months before `now`, in seconds since 1970 (the 31st becomes the last day of a shorter month).
pub fn months_before(now: i64, months: u32) -> i64 {
    let (y, m, d) = time::civil_from_days(now.div_euclid(86_400));
    let (y, m) = time::add_months(y, m, -(months as i32));
    let last = time::days_from_civil(if m == 12 { y + 1 } else { y }, if m == 12 { 1 } else { m + 1 }, 1) - time::days_from_civil(y, m, 1);
    time::days_from_civil(y, m, d.min(last as u32)) * 86_400 + now.rem_euclid(86_400)
}

/// The age limit of the fetch (ZAM-049): the narrower of the fetch window and the retention that is on and confirmed
/// (a ticket the retention would remove at once is not fetched to begin with); `None`: every ticket.
pub fn horizon_months(r: &CacheRetention) -> Option<u32> {
    let kept = if r.zammad_confirmed { r.zammad_months } else { None };
    [r.zammad_fetch_months, kept].into_iter().flatten().min()
}

/// [`horizon_months`] as a time: tickets last updated before it are not fetched.
pub fn horizon(r: &CacheRetention, now: i64) -> Option<i64> {
    horizon_months(r).map(|m| months_before(now, m))
}

// ---------------------------------------------------------------- the retired ids

/// The ids of the tickets the retention deleted, on this computer (ZAM-047).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Retired {
    pub(crate) version: u64,
    pub(crate) ids: BTreeSet<u64>,
}

impl Versioned for Retired {
    const CURRENT: u64 = 1;
    const WHAT: &'static str = "retired Zammad tickets";
    fn step(_json: &mut Map<String, Value>, from: u64) {
        match from {
            0 => {}
            _ => unreachable!("no migration from version {from}"),
        }
    }
}

/// The ending of the file of the retired ids, which sits next to the sync state of the account.
pub(crate) const RETIRED_END: &str = ".retired.json";

/// The file of the retired ids that belongs to a sync state file (`<name>.json`: `<name>.retired.json`).
pub(crate) fn retired_path(state_path: &Path) -> PathBuf {
    state_path.with_extension("retired.json")
}

impl Retired {
    pub(crate) fn load(path: &Path) -> Retired {
        crate::vault_state::load::<Retired>(path).value
    }

    pub(crate) fn save(&self, path: &Path) -> Result<(), String> {
        crate::vault_state::save(path, self, true).map(|_| ()).map_err(|e| format!("could not save the retired tickets {}: {e}", path.display()))
    }
}

// ---------------------------------------------------------------- the notes

/// What the retention knows of the note of a ticket.
#[derive(Clone, Debug)]
pub(crate) struct TicketNote {
    pub(crate) path: PathBuf,
    pub(crate) id: u64,
    pub(crate) number: String,
    /// the front matter's `created`, which names the month folder of the files
    pub(crate) created: String,
    /// the ticket's last update, seconds since 1970; None when the note has no readable date
    pub(crate) updated: Option<i64>,
    pub(crate) anonymized: bool,
    pub(crate) bytes: u64,
}

/// The ticket notes of one account below its folder: found by their front matter like the sync finds them (ZAM-050).
pub(crate) fn notes(root: &Path, place: &Place) -> Vec<TicketNote> {
    let mut files = Vec::new();
    notes_below(&root.join(&place.folder), true, 0, &mut files);
    let mut out = Vec::new();
    for p in files {
        if p.file_name().is_some_and(|n| n.to_string_lossy().contains(MY_EDIT)) {
            continue;
        }
        let Ok(mut f) = crate::fsutil::open_read(&p) else { continue };
        let mut buf = Vec::new();
        if (&mut f).take(HEADER_BYTES as u64).read_to_end(&mut buf).is_err() {
            continue;
        }
        let values = crate::markdown::front_matter_values(&String::from_utf8_lossy(&buf));
        let get = |k: &str| values.iter().find(|(key, _)| key == k).and_then(|(_, v)| v.first().cloned());
        if get("type").as_deref() != Some("zammad-ticket") || get(ZAMMAD_ACCOUNT).as_deref() != Some(place.account.as_str()) {
            continue;
        }
        let Some(id) = get("zammad-id").and_then(|v| v.parse().ok()) else { continue };
        let updated = get("zammad-updated-at").or_else(|| get("updated")).and_then(|u| parse_iso_utc(&u));
        let bytes = std::fs::metadata(&p).map(|m| m.len()).unwrap_or(0);
        out.push(TicketNote { path: p, id, number: get("number").unwrap_or_default(), created: get("created").unwrap_or_default(), updated, anonymized: get(ANONYMIZED).is_some(), bytes });
    }
    out.sort_by(|a, b| a.path.cmp(&b.path));
    out
}

const ZAMMAD_ACCOUNT: &str = "zammad-account";

impl TicketNote {
    /// The folder of the files of the ticket, when it exists: `<folder>/data/<YYYY>/<MM>/<number> <title> files`
    /// (ZAM-053), found by the number, so a note that the person renamed or moved has its files found too.
    pub(crate) fn file_dirs(&self, root: &Path, place: &Place) -> Vec<PathBuf> {
        let Some(month) = note::month_of_created(&self.created) else { return vec![] };
        let Some(name) = attachments::find_dir(root, &place.folder, month, &self.number) else { return vec![] };
        let dir = root.join(crate::addons::layout::data_dir(Path::new(&place.folder), month)).join(name);
        if std::fs::symlink_metadata(&dir).is_ok_and(|m| m.is_dir()) {
            vec![dir]
        } else {
            vec![]
        }
    }

    /// Whether the retention touches the note: older than the limit, and not an anonymized note that it would only anonymize again.
    fn due(&self, cutoff: i64, action: ZammadAction) -> bool {
        self.updated.is_some_and(|u| u < cutoff) && !(self.anonymized && action == ZammadAction::Anonymize)
    }
}

/// What the notes of the accounts come to (USE-029): the cache row of the tickets.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Survey {
    pub entries: u64,
    pub bytes: u64,
    pub oldest: Option<i64>,
    /// the notes that the retention would touch now
    pub due: u64,
}

/// Count the ticket notes with their files; `limit` is the retention months and action (None: off, nothing is due).
pub fn survey(root: &Path, places: &[Place], limit: Option<(u32, ZammadAction)>, now: i64) -> Survey {
    let mut s = Survey::default();
    for place in places {
        for n in notes(root, place) {
            s.entries += 1;
            s.bytes += n.bytes + n.file_dirs(root, place).iter().map(|d| crate::data_usage::files::tree_stats(d).bytes).sum::<u64>();
            if let Some(u) = n.updated {
                s.oldest = Some(s.oldest.map_or(u, |o| o.min(u)));
            }
            if limit.is_some_and(|(months, action)| n.due(months_before(now, months), action)) {
                s.due += 1;
            }
        }
        // the contact notes come with the tickets (ZAM-046, ZAM-048): counted, and due when no younger ticket names the person
        let contacts = contact_notes(root, place);
        s.entries += contacts.len() as u64;
        s.bytes += contacts.iter().map(|c| c.bytes).sum::<u64>();
        if let Some((months, _)) = limit {
            s.due += due_contacts(root, place, months_before(now, months)).len() as u64;
        }
    }
    s
}

// ---------------------------------------------------------------- the contacts

/// A contact note of an account in the contacts book (ZAM-061).
#[derive(Clone, Debug)]
struct ContactNote {
    path: PathBuf,
    /// the vault path without `.md`, the target of the links of the ticket notes (ZAM-056)
    link: String,
    /// the lower-case name
    name: String,
    bytes: u64,
}

/// The contact notes of the account below the contacts book, found by their front matter like the sync finds them.
fn contact_notes(root: &Path, place: &Place) -> Vec<ContactNote> {
    if place.contacts.is_empty() {
        return Vec::new();
    }
    let mut files = Vec::new();
    notes_below(&root.join(&place.contacts), true, 0, &mut files);
    let mut out = Vec::new();
    for p in files {
        let Ok(mut f) = crate::fsutil::open_read(&p) else { continue };
        let mut buf = Vec::new();
        if (&mut f).take(HEADER_BYTES as u64).read_to_end(&mut buf).is_err() {
            continue;
        }
        let values = crate::markdown::front_matter_values(&String::from_utf8_lossy(&buf));
        let get = |k: &str| values.iter().find(|(key, _)| key == k).and_then(|(_, v)| v.first().cloned());
        if get("type").as_deref() != Some("person") || get("source").as_deref() != Some("zammad") || get(ZAMMAD_ACCOUNT).as_deref() != Some(place.account.as_str()) {
            continue;
        }
        let link = crate::vault::rel_to_string(&p.strip_prefix(root).unwrap_or(&p).with_extension(""));
        let bytes = std::fs::metadata(&p).map(|m| m.len()).unwrap_or(0);
        out.push(ContactNote { path: p, link, name: get("name").unwrap_or_default().trim().to_lowercase(), bytes });
    }
    out
}

/// The contact notes that no ticket note of the account from `cutoff` on names: by a link to the note, or by the
/// name in `owner`, `customer` or `people` (a note the person moved is still named by its name). A ticket note
/// without a readable date counts as younger. The tickets that are older are being deleted or anonymized, so
/// they do not keep a person (ZAM-048).
fn due_contacts(root: &Path, place: &Place, cutoff: i64) -> Vec<ContactNote> {
    let contacts = contact_notes(root, place);
    if contacts.is_empty() {
        return contacts;
    }
    let (mut targets, mut names) = (BTreeSet::new(), BTreeSet::new());
    for n in notes(root, place).into_iter().filter(|n| n.updated.is_none_or(|u| u >= cutoff)) {
        let Ok(mut f) = crate::fsutil::open_read(&n.path) else { continue };
        let mut buf = Vec::new();
        if (&mut f).take(HEADER_BYTES as u64).read_to_end(&mut buf).is_err() {
            continue;
        }
        for (key, values) in crate::markdown::front_matter_values(&String::from_utf8_lossy(&buf)) {
            if !matches!(key.as_str(), "owner" | "customer" | "people") {
                continue;
            }
            for v in values {
                match v.trim().strip_prefix("[[").and_then(|r| r.strip_suffix("]]")) {
                    Some(inner) => {
                        let (target, shown) = inner.split_once('|').unwrap_or((inner, inner.rsplit('/').next().unwrap_or(inner)));
                        targets.insert(target.trim().to_string());
                        names.insert(shown.trim().to_lowercase());
                    }
                    None => {
                        names.insert(v.trim().to_lowercase());
                    }
                }
            }
        }
    }
    contacts.into_iter().filter(|c| !targets.contains(&c.link) && (c.name.is_empty() || !names.contains(&c.name))).collect()
}

// ---------------------------------------------------------------- the run

/// The salt of the pseudonyms of this vault, made once and kept in `.shale/` (it travels with the vault, so a person
/// has the same pseudonym on every computer, and no other vault has it).
fn salt(root: &Path) -> Result<String, String> {
    let file = crate::device_local::local_dir(root).join(SALT_FILE);
    if let Ok(s) = crate::fsutil::read_to_string(&file) {
        if !s.trim().is_empty() {
            return Ok(s.trim().to_string());
        }
    }
    let fresh = crate::random::random_hex(16);
    if let Some(dir) = file.parent() {
        crate::device_local::write_path(root, dir).map_err(|e| format!("could not make {}: {e}", dir.display()))?;
        std::fs::create_dir_all(dir).map_err(|e| format!("could not make {}: {e}", dir.display()))?;
    }
    crate::device_local::write_path(root, &file).map_err(|e| format!("could not save the salt of the pseudonyms {}: {e}", file.display()))?;
    crate::fsutil::write_atomic(&file, fresh.as_bytes()).map_err(|e| format!("could not save the salt of the pseudonyms {}: {e}", file.display()))?;
    Ok(fresh)
}

/// Run the retention in the vault at `root`: every ticket note older than the limit is deleted (moved to the trash) or
/// anonymized as the settings say. Does nothing while the retention is off or was not confirmed (ZAM-046). The
/// first error is returned after every note was tried; what was done before it stays done.
pub fn run(root: &Path, places: &[Place], state_dir: &Path, r: &CacheRetention, now: i64) -> Result<Freed, String> {
    let (Some(months), true) = (r.zammad_months, r.zammad_confirmed) else { return Ok(Freed::default()) };
    let cutoff = months_before(now, months);
    let (action, date) = (r.zammad_action, iso_utc(now)[..10].to_string());
    let mut freed = Freed::default();
    let mut first_error: Option<String> = None;
    let mut fail = |e: String| {
        first_error.get_or_insert(e);
    };
    // the vault with its link index, opened when the first ticket with files needs it (ZAM-119, ZAM-120)
    let mut shared = Shared::new(root);
    for place in places {
        let due: Vec<TicketNote> = notes(root, place).into_iter().filter(|n| n.due(cutoff, action)).collect();
        // the contacts first, from the tickets as they are now: a person that no younger ticket names (ZAM-048)
        let gone = due_contacts(root, place, cutoff);
        if due.is_empty() && gone.is_empty() {
            continue;
        }
        let retired_file = retired_path(&state::path_of(state_dir, &place.account, root));
        let mut retired = Retired::load(&retired_file);
        let tickets_due = !due.is_empty();
        for n in due {
            let size = n.bytes + n.file_dirs(root, place).iter().map(|d| crate::data_usage::files::tree_stats(d).bytes).sum::<u64>();
            let done = match action {
                ZammadAction::Delete => delete(root, place, &n, &mut shared).map(|()| {
                    retired.ids.insert(n.id);
                }),
                ZammadAction::Anonymize => salt(root).and_then(|s| anonymize_note(root, place, &n, &s, &date, &mut shared)),
            };
            shared.refresh();
            match done {
                Ok(()) => {
                    freed.entries += 1;
                    freed.bytes += size;
                }
                Err(e) => fail(e),
            }
        }
        if tickets_due {
            if let Err(e) = retired.save(&retired_file) {
                fail(e);
            }
        }
        // a contact note goes to the trash with either action: a pseudonymized person note would be of no use, and the
        // trash keeps it for the days the vault keeps it (the sync writes it anew when a ticket names the person again)
        for c in gone {
            match to_trash(root, &c.path) {
                Ok(()) => {
                    freed.entries += 1;
                    freed.bytes += c.bytes;
                }
                Err(e) => fail(e),
            }
        }
    }
    first_error.map_or(Ok(freed), Err)
}

fn to_trash(root: &Path, path: &Path) -> Result<(), String> {
    let rel = path.strip_prefix(root).map_err(|_| format!("{} is not in the vault", path.display()))?;
    crate::vault::move_to_trash(root, rel).map(|_| ()).map_err(|e| format!("could not move {} to the trash: {e}", rel.display()))
}

/// The vault of a run of the retention, for the files that another note still links to (ZAM-119, ZAM-120): opened when the
/// first ticket with files needs its link index, and brought up to date after each ticket.
struct Shared {
    root: PathBuf,
    vault: Option<crate::vault::Vault>,
    /// the addons folder of the vault (vault-relative), whose `shared/` folder takes the files
    addons: PathBuf,
}

impl Shared {
    fn new(root: &Path) -> Shared {
        let settings = crate::vault_state::VaultData::load(root).0.settings;
        let addons = crate::addons::path::check_addons_name(&settings.addons_folder).map(|p| p.as_path().to_path_buf()).unwrap_or_else(|_| PathBuf::from(crate::addons::DEFAULT_FOLDER));
        Shared { root: root.to_path_buf(), vault: None, addons }
    }

    /// The files below the folders `dirs` (vault-relative), each of them one that a note other than `note` links to.
    fn linked_by_others(&mut self, dirs: &[PathBuf], note: &Path) -> Result<Vec<PathBuf>, String> {
        if dirs.is_empty() {
            return Ok(vec![]);
        }
        if self.vault.is_none() {
            self.vault = Some(crate::vault::Vault::open(&self.root).map_err(|e| format!("could not read the vault's links: {e}"))?);
        }
        let Some(vault) = self.vault.as_ref() else { return Ok(vec![]) };
        let mut found = vec![];
        for dir in dirs {
            for file in files_below(&self.root.join(dir)) {
                let Ok(rel) = file.strip_prefix(&self.root) else { continue };
                if crate::addons::shared::linked_by_others(vault, rel, note) {
                    found.push(rel.to_path_buf());
                }
            }
        }
        Ok(found)
    }

    /// Move every file of the ticket's folders that another note links to into the shared folder (ZAM-119, ZAM-120, ADDON-032):
    /// the links to it, the ticket's own included, now name the new place. What is left in the folders is only the ticket's.
    fn keep(&mut self, root: &Path, place: &Place, n: &TicketNote) -> Result<(), String> {
        let dirs: Vec<PathBuf> = n.file_dirs(root, place).iter().filter_map(|d| d.strip_prefix(root).ok().map(Path::to_path_buf)).collect();
        let note = n.path.strip_prefix(root).map_err(|_| format!("{} is not in the vault", n.path.display()))?.to_path_buf();
        let files = self.linked_by_others(&dirs, &note)?;
        let month = crate::addons::layout::current_month();
        for file in files {
            if let Some(vault) = self.vault.as_mut() {
                crate::addons::shared::move_to_shared(vault, &file, &self.addons, month)?;
            }
        }
        Ok(())
    }

    /// Let the index see what the retention did to the files.
    fn refresh(&mut self) {
        if let Some(vault) = self.vault.as_mut() {
            vault.rescan();
        }
    }
}

/// Every file below `dir`, in folders and files of any depth.
fn files_below(dir: &Path) -> Vec<PathBuf> {
    let mut out = vec![];
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let Ok(kind) = e.file_type() else { continue };
        if kind.is_dir() {
            out.extend(files_below(&e.path()));
        } else if kind.is_file() {
            out.push(e.path());
        }
    }
    out
}

/// Delete (ZAM-047, ZAM-119): the files of the ticket that another note links to move to the shared folder, the rest of the
/// files go to the trash, then the note, all to the vault's trash.
fn delete(root: &Path, place: &Place, n: &TicketNote, shared: &mut Shared) -> Result<(), String> {
    shared.keep(root, place, n)?;
    for d in n.file_dirs(root, place) {
        to_trash(root, &d)?;
    }
    to_trash(root, &n.path)
}

/// Anonymize (ZAM-048, ZAM-120): a file another note links to stays in the vault (the shared folder), the note is written
/// anew without the people and without its own links to files, and the files only the ticket linked go to the trash.
fn anonymize_note(root: &Path, place: &Place, n: &TicketNote, salt: &str, date: &str, shared: &mut Shared) -> Result<(), String> {
    shared.keep(root, place, n)?;
    // (read after the move: the rewrite of the links changed the note)
    let text = crate::fsutil::read_to_string(&n.path).map_err(|e| format!("could not read {}: {e}", n.path.display()))?;
    let text = anonymize(&text, salt, date);
    crate::fsutil::write_atomic_in(root, &n.path, text.as_bytes()).map_err(|e| format!("could not write {}: {e}", n.path.display()))?;
    for d in n.file_dirs(root, place) {
        to_trash(root, &d)?;
    }
    Ok(())
}

// ---------------------------------------------------------------- anonymizing

/// The pseudonym of a name, an address or a number: `Person-` and six hex digits of a hash with the vault's salt, the same
/// everywhere in the vault for the same value (ZAM-048).
pub(crate) fn pseudonym(salt: &str, value: &str) -> String {
    format!("Person-{}", &crate::digest::sha256_hex(format!("{salt}\0{}", value.trim().to_lowercase()).as_bytes())[..6])
}

fn unquote(v: &str) -> &str {
    v.trim().trim_matches(|c| c == '"' || c == '\'')
}

/// The names and addresses a note knows of its people: `owner`, `customer` and `people` of the front matter, and
/// `from`, `to` and `cc` of the article blocks.
fn known_names(text: &str) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    let mut add = |raw: &str| {
        let raw = unquote(raw);
        let name = note::name_of(raw);
        for part in name.split(" via ") {
            let part = unquote(part);
            // a short word would also be found inside other words
            if part.chars().count() >= 3 && !part.contains('@') {
                names.insert(part.to_string());
            }
        }
    };
    for (key, values) in crate::markdown::front_matter_values(text) {
        if matches!(key.as_str(), "owner" | "customer" | "people") {
            values.iter().for_each(|v| add(v));
        }
    }
    let mut in_block = false;
    for line in text.lines() {
        if line.starts_with(FENCE) {
            in_block = true;
        } else if in_block && line.starts_with("```") {
            in_block = false;
        } else if in_block {
            if let Some(v) = ["from:", "to:", "cc:"].iter().find_map(|k| line.strip_prefix(k)) {
                unquote(v).split(',').filter(|c| c.contains('<')).for_each(&mut add);
            }
        }
    }
    names
}

/// Replace every address (`name@host.tld`) by its pseudonym.
fn replace_addresses(text: &str, salt: &str) -> String {
    let b = text.as_bytes();
    let local = |c: u8| c.is_ascii_alphanumeric() || b"._%+-'".contains(&c);
    let domain = |c: u8| c.is_ascii_alphanumeric() || c == b'.' || c == b'-';
    let (mut out, mut last, mut i) = (String::new(), 0, 0);
    while i < b.len() {
        if b[i] != b'@' {
            i += 1;
            continue;
        }
        let mut start = i;
        while start > last && local(b[start - 1]) {
            start -= 1;
        }
        let mut end = i + 1;
        while end < b.len() && domain(b[end]) {
            end += 1;
        }
        while end > i + 1 && b[end - 1] == b'.' {
            end -= 1;
        }
        let host = &text[i + 1..end];
        if start < i && host.contains('.') && !host.starts_with('.') {
            out.push_str(&text[last..start]);
            out.push_str(&pseudonym(salt, &text[start..end]));
            last = end;
        }
        i = end.max(i + 1);
    }
    out.push_str(&text[last..]);
    out
}

/// Replace a phone number (starts with `+` or `0`, at least seven digits) by its pseudonym.
fn replace_phones(line: &str, salt: &str) -> String {
    let chars: Vec<char> = line.chars().collect();
    let (mut out, mut i) = (String::new(), 0);
    while i < chars.len() {
        let starts = (chars[i] == '+' || chars[i] == '0') && (i == 0 || !chars[i - 1].is_alphanumeric());
        if starts {
            let mut end = i + 1;
            while end < chars.len() && (chars[end].is_ascii_digit() || matches!(chars[end], ' ' | '-' | '/' | '(' | ')')) {
                end += 1;
            }
            while end > i && !chars[end - 1].is_ascii_digit() {
                end -= 1;
            }
            let digits: String = chars[i..end].iter().filter(|c| c.is_ascii_digit()).collect();
            if digits.len() >= 7 {
                out.push_str(&pseudonym(salt, &digits));
                i = end;
                continue;
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

/// A link to a person that the pseudonym made a dead link (`[[Person-1a2b3c]]`) is plain text.
fn unlink_people(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find("[[Person-") {
        let after = &rest[at + 2..];
        match after.find("]]") {
            Some(end) if !after[..end].contains(['\n', '[']) => {
                out.push_str(&rest[..at]);
                out.push_str(&after[..end]);
                rest = &after[end + 2..];
            }
            _ => {
                out.push_str(&rest[..at + 2]);
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// A link or embed of a file of the ticket (`![[Zammad-Tickets/data/2026/11/2026 files/x.png]]`, or of a file that moved to
/// the shared folder, `![[addons/shared/data/2026/12/<hash>.png]]`, or one that carries the name of one of the ticket's
/// `names` of attachments as its text): the ticket's own link goes (ZAM-120), so the note says that the file is gone.
fn drop_file_links(line: &str, names: &BTreeSet<String>) -> String {
    let mut out = String::new();
    let mut rest = line;
    while let Some(at) = rest.find("[[") {
        let after = &rest[at + 2..];
        let Some(end) = after.find("]]") else { break };
        let target = &after[..end];
        let (path, alias) = target.split_once('|').map_or((target, None), |(p, a)| (p, Some(a.trim())));
        if (path.contains("/data/") && path.contains(" files/")) || path.contains("shared/data/") || alias.is_some_and(|a| names.contains(a)) {
            let from = if rest[..at].ends_with('!') { at - 1 } else { at };
            out.push_str(&rest[..from]);
            out.push_str("(file removed)");
        } else {
            out.push_str(&rest[..at + 2 + end + 2]);
        }
        rest = &after[end + 2..];
    }
    out.push_str(rest);
    out
}

/// The names of the attachments that the article blocks of a note list (`attachments: [a.pdf, b.png]`).
fn attachment_names(text: &str) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    let mut in_block = false;
    for line in text.lines() {
        if line.starts_with(FENCE) {
            in_block = true;
        } else if in_block && line.starts_with("```") {
            in_block = false;
        } else if let (true, Some(list)) = (in_block, line.strip_prefix("attachments:")) {
            names.extend(list.trim().trim_start_matches('[').trim_end_matches(']').split(',').map(|n| unquote(n).to_string()).filter(|n| !n.is_empty()));
        }
    }
    names
}

/// The people of the front matter (`owner`, `customer`, `people`) as plain names: a `[[link|Name]]` to their contact note
/// (ZAM-056) becomes `Name`, so that the pseudonym replaces the name and no link to the person's note stays (ZAM-048).
fn plain_people_links(text: &str, fm: usize) -> String {
    let plain = |line: &str| {
        let (mut out, mut rest) = (String::new(), line);
        while let Some(at) = rest.find("[[") {
            let after = &rest[at + 2..];
            let Some(end) = after.find("]]") else { break };
            let inner = &after[..end];
            out.push_str(&rest[..at]);
            out.push_str(inner.rsplit_once('|').map_or_else(|| inner.rsplit('/').next().unwrap_or(inner), |(_, shown)| shown));
            rest = &after[end + 2..];
        }
        out.push_str(rest);
        out
    };
    text.split('\n').enumerate().map(|(i, line)| if i < fm && ["owner:", "customer:", "people:"].iter().any(|k| line.starts_with(k)) { plain(line) } else { line.to_string() }).collect::<Vec<_>>().join("\n")
}

/// The note of a ticket without the people (ZAM-048): names, addresses and phone numbers become stable pseudonyms,
/// the file links and the names of the attachments go, `zammad-anonymized: <date>` is written and the hash of the sync
/// with it (the sync never touches the note again).
pub(crate) fn anonymize(text: &str, salt: &str, date: &str) -> String {
    let fm = crate::markdown::front_matter_lines(text);
    if fm == 0 {
        return text.to_string();
    }
    let text = &plain_people_links(text, fm);
    let mut names: Vec<String> = known_names(text).into_iter().collect();
    names.sort_by_key(|n| std::cmp::Reverse(n.chars().count()));
    // addresses first, so that a name in front of one is found by itself
    let mut work = replace_addresses(text, salt);
    for n in &names {
        work = work.replace(n.as_str(), &pseudonym(salt, n));
    }
    let files = attachment_names(&work);
    let lines: Vec<&str> = work.split('\n').collect();
    let mut out: Vec<String> = Vec::with_capacity(lines.len() + 1);
    let mut in_block = false;
    let mut marked = false;
    for (i, line) in lines.iter().enumerate() {
        if i < fm {
            // the front matter: the hash goes, the mark follows the last `zammad-` key
            if line.starts_with("zammad-hash:") || line.starts_with(&format!("{ANONYMIZED}:")) {
                continue;
            }
            if i == fm - 1 && !marked {
                out.push(format!("{ANONYMIZED}: {date}"));
                marked = true;
            }
            out.push((*line).to_string());
            continue;
        }
        if line.starts_with(FENCE) {
            in_block = true;
        } else if in_block && line.starts_with("```") {
            in_block = false;
        } else if in_block {
            if !line.starts_with("attachments:") {
                out.push((*line).to_string());
            }
            continue;
        }
        out.push(replace_phones(&drop_file_links(line, &files), salt));
    }
    unlink_people(&out.join("\n"))
}

#[cfg(test)]
#[path = "retention_tests.rs"]
mod tests;
