//! The matching engine of the contacts with the own address book (ADR-0054 §6, ZAM-063 to ZAM-065), in this order:
//! (1) the organisation's user ID (the `user_id_field` of the contact's source, `org-user-id` in its note, and the
//! property of the own notes named by the `id_property` of their address book), (2) any e-mail address, (3) the normalised full name, case
//! ignored. An ID or an address that fits more than one own note, and a name that is not unique on both sides, is **not**
//! linked: it is a *possible match* the person confirms or rejects (ZAM-064).
//!
//! The result is written on the **source's** note (the Zammad contact), as `own-contact`, `own-contact-match` and, for a possible
//! match, `own-contact-possible` (`matching.rs` names the keys); a note the person decided on is never changed by a run
//! (ZAM-065). **No run writes into an own note** (ZAM-067): the own notes are only read.
//!
//! Everything here is pure text and files below the contacts book. It is the host's service (EXT-115, `service.rs`): it runs after
//! every run of an add-on that has an address-book family and when an own note changes, and knows no source.

use super::matching::{link_to, MANUAL, NONE, OWN_CONTACT, OWN_MATCH, OWN_POSSIBLE};
use crate::git::TreeGuard;
use crate::i18n::tr;
use crate::import::people::{clean_name, emails_in};
use crate::markdown;
use crate::properties::{self, Value};
use crate::property_doc::{Holds, Property};
use crate::vault::FailedTexts;
use std::collections::HashMap;
use std::io::Read as _;
use std::path::{Component, Path, PathBuf};

/// The bytes of a note, its text and its form, or nothing when the note is gone.
type ReadNote = Option<(Vec<u8>, String, Option<crate::vault::NoteForm>)>;

/// The most of an own note that is read: addresses are looked for in its text (as for a mail, `import::people`).
const READ_BYTES: u64 = 256 * 1024;
/// How deep below a folder of an address book its notes are read.
const MAX_DEPTH: usize = 8;

/// The notes below a folder, in name order; a link to a folder is not followed, so the walk stays inside the folder. The hidden files of an
/// interrupted save (`shale_fsio::is_save_leftover`) are no notes: they would count a person twice (DATA-022).
fn notes_below(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let mut entries: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
    entries.sort();
    for p in entries {
        if p.file_name().is_some_and(|n| shale_fsio::is_save_leftover(&n.to_string_lossy())) {
            continue;
        }
        let Ok(meta) = std::fs::symlink_metadata(&p) else { continue };
        if meta.is_dir() {
            if depth < MAX_DEPTH {
                notes_below(&p, depth + 1, out);
            }
        } else if meta.is_file() && p.extension().is_some_and(|e| e.eq_ignore_ascii_case("md")) {
            out.push(p);
        }
    }
}

/// How a link was found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum How {
    Id,
    Email,
    Name,
}

impl How {
    /// The value of `own-contact-match`.
    pub(crate) fn word(self) -> &'static str {
        match self {
            How::Id => "id",
            How::Email => "email",
            How::Name => "name",
        }
    }
}

/// What the matching found for one Zammad contact.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Found {
    Nothing,
    /// the path (vault-relative, `/`, without `.md`) of the one own note, and how it was found
    Linked(String, How),
    /// own notes that fit and are not told apart: the person decides (ZAM-064)
    Possible(Vec<String>),
}

/// A name as it is compared: quotes and extra spaces removed, `Müller, Hans` as `Hans Müller`, case ignored.
pub(crate) fn name_key(n: &str) -> String {
    clean_name(n).to_lowercase()
}

/// One note of the own address book, as far as the matching reads it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct OwnNote {
    /// vault-relative, with `/`, without `.md`
    pub(crate) path: String,
    names: Vec<String>,
    emails: Vec<String>,
    /// the value of the account's own ID property, lower case; empty: none
    id: String,
}

impl OwnNote {
    /// The note at `path` with this `text`; None for a note of the Zammad sync (a book of kind `own` never holds one, but a
    /// folder that contains the contacts book would) .
    pub(crate) fn from_text(path: &str, text: &str, id_property: &str) -> Option<OwnNote> {
        let values = markdown::front_matter_values(text);
        let first = |k: &str| values.iter().find(|(key, _)| key == k).and_then(|(_, v)| v.first()).map(|v| v.trim().to_string()).unwrap_or_default();
        if first("source") == "zammad" {
            return None;
        }
        let stem = path.rsplit('/').next().unwrap_or(path);
        let mut names: Vec<String> = Vec::new();
        for n in [name_key(stem), name_key(&first("name"))] {
            if !n.is_empty() && !names.contains(&n) {
                names.push(n);
            }
        }
        let mut emails = emails_in(text);
        emails.sort();
        emails.dedup();
        let id = if id_property.trim().is_empty() { String::new() } else { first(&id_property.trim().to_lowercase()).to_lowercase() };
        Some(OwnNote { path: path.to_string(), names, emails, id })
    }
}

/// The own address book as the matching looks things up.
pub(crate) struct Own {
    notes: Vec<OwnNote>,
    by_id: HashMap<String, Vec<usize>>,
    by_email: HashMap<String, Vec<usize>>,
    by_name: HashMap<String, Vec<usize>>,
}

/// The paths of the notes at these positions, in path order.
fn paths(own: &Own, at: &[usize]) -> Vec<String> {
    at.iter().map(|i| own.notes[*i].path.clone()).collect()
}

impl Own {
    pub(crate) fn new(mut notes: Vec<OwnNote>) -> Own {
        notes.sort_by(|a, b| a.path.cmp(&b.path));
        notes.dedup_by(|a, b| a.path == b.path);
        let mut own = Own { notes, by_id: HashMap::new(), by_email: HashMap::new(), by_name: HashMap::new() };
        for (i, n) in own.notes.iter().enumerate() {
            if !n.id.is_empty() {
                own.by_id.entry(n.id.clone()).or_default().push(i);
            }
            for e in &n.emails {
                own.by_email.entry(e.clone()).or_default().push(i);
            }
            for k in &n.names {
                own.by_name.entry(k.clone()).or_default().push(i);
            }
        }
        own
    }

    /// The own note of a Zammad contact (ZAM-063, ZAM-064): the first step that finds anything decides; a step that finds
    /// more than one note, or a name that `same_name` Zammad contacts have (the contact itself included), links nothing and
    /// offers the notes as a possible match.
    pub(crate) fn find(&self, who: &Wanted, same_name: usize) -> Found {
        let one = |at: Vec<usize>, how: How| match at.len() {
            0 => None,
            1 => Some(Found::Linked(self.notes[at[0]].path.clone(), how)),
            _ => Some(Found::Possible(paths(self, &at))),
        };
        if !who.org_id.is_empty() {
            if let Some(f) = one(self.by_id.get(&who.org_id.to_lowercase()).cloned().unwrap_or_default(), How::Id) {
                return f;
            }
        }
        let mut at: Vec<usize> = who.emails.iter().flat_map(|e| self.by_email.get(&e.to_lowercase()).cloned().unwrap_or_default()).collect();
        at.sort_unstable();
        at.dedup();
        if let Some(f) = one(at, How::Email) {
            return f;
        }
        let at = self.by_name.get(&name_key(&who.name)).cloned().unwrap_or_default();
        match at.len() {
            0 => Found::Nothing,
            1 if same_name == 1 => Found::Linked(self.notes[at[0]].path.clone(), How::Name),
            _ => Found::Possible(paths(self, &at)),
        }
    }
}

/// What a Zammad contact note says of the person.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Wanted {
    pub(crate) name: String,
    pub(crate) emails: Vec<String>,
    pub(crate) org_id: String,
}

impl Wanted {
    pub(crate) fn from_text(text: &str) -> Wanted {
        let values = markdown::front_matter_values(text);
        let all = |k: &str| values.iter().find(|(key, _)| key == k).map(|(_, v)| v.clone()).unwrap_or_default();
        let mut emails: Vec<String> = Vec::new();
        for e in all("email").into_iter().chain(all("emails")) {
            let e = e.trim().to_lowercase();
            if e.contains('@') && !emails.contains(&e) {
                emails.push(e);
            }
        }
        Wanted { name: all("name").first().cloned().unwrap_or_default(), emails, org_id: all("org-user-id").first().map(|v| v.trim().to_string()).unwrap_or_default() }
    }
}

/// Whether a person decided about the note: a link made by hand, or a match rejected. A run leaves it alone (ZAM-065).
pub(crate) fn decided(text: &str) -> bool {
    let values = markdown::front_matter_values(text);
    let first = |k: &str| values.iter().find(|(key, _)| key == k).and_then(|(_, v)| v.first()).map(|v| v.trim().to_lowercase()).unwrap_or_default();
    first(OWN_CONTACT) == NONE || first(OWN_MATCH) == MANUAL
}

/// `text` with the keys of the matching as `found` says; the same text when they are so already. A note that a person
/// decided about (`decided`) is returned as it is (ZAM-065).
pub(crate) fn apply(text: &str, found: &Found) -> String {
    if decided(text) {
        return text.to_string();
    }
    let without = |t: String, keys: &[&str]| keys.iter().fold(t, |t, k| crate::note_props::remove_property(&t, k));
    match found {
        Found::Linked(path, how) => {
            let t = properties::write(text, OWN_CONTACT, &Value::Text(link_to(path)));
            let t = properties::write(&t, OWN_MATCH, &Value::Text(how.word().to_string()));
            without(t, &[OWN_POSSIBLE])
        }
        Found::Possible(paths) => {
            let t = without(text.to_string(), &[OWN_CONTACT, OWN_MATCH]);
            properties::write(&t, OWN_POSSIBLE, &Value::List(paths.iter().map(|p| link_to(p)).collect()))
        }
        Found::Nothing => without(text.to_string(), &[OWN_CONTACT, OWN_MATCH, OWN_POSSIBLE]),
    }
}

/// A folder of an address book that stays inside the vault.
fn inside(folder: &str) -> bool {
    !folder.is_empty() && Path::new(folder).components().all(|c| matches!(c, Component::Normal(_)))
}

/// An own address book as the matching reads it: its folder (vault-relative) and the property of its notes that holds the organisation's
/// user ID (`AddressBook::id_property`, EXT-115; empty: none).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct OwnBook {
    pub(crate) folder: String,
    pub(crate) id_property: String,
}

/// The own address book on disk: the notes of the folders of the own books (vault-relative) and below them, each with the ID property of its
/// book. A note that two books reach belongs to the first. Only read.
pub(crate) fn read_own(root: &Path, books: &[OwnBook]) -> Own {
    let mut notes = Vec::new();
    for book in books {
        let folder = book.folder.trim().trim_matches('/');
        if !inside(folder) {
            continue;
        }
        let mut files = Vec::new();
        notes_below(&root.join(folder), 0, &mut files);
        // (a conflict copy of a note that is there is no second person, SYNC-133)
        for p in files.into_iter().filter(|p| !is_conflict_copy(p)) {
            let Ok(mut file) = crate::fsutil::open_read(&p) else { continue };
            let mut buf = Vec::new();
            if (&mut file).take(READ_BYTES).read_to_end(&mut buf).is_err() {
                continue;
            }
            let Ok(rel) = p.strip_prefix(root) else { continue };
            let path = crate::vault::rel_to_string(&rel.with_extension(""));
            notes.extend(OwnNote::from_text(&path, crate::vault::without_mark(&String::from_utf8_lossy(&buf)), &book.id_property));
        }
    }
    Own::new(notes)
}

/// The own address books of the vault: its books of kind `own` that have a folder, in order.
pub(crate) fn own_books(settings: &crate::vault_state::VaultSettings) -> Vec<OwnBook> {
    settings
        .books()
        .into_iter()
        .filter(|b| b.kind == crate::vault_state::BookKind::Own)
        .map(|b| OwnBook { folder: b.folder.trim().trim_matches('/').to_string(), id_property: b.id_property.trim().to_string() })
        .filter(|b| !b.folder.is_empty())
        .collect()
}

/// The notes of a contact family on disk: the files below `folder` that have a value for every identity key of the family, so a note the person
/// moved below the folder is found and a stray file is not (ADDON-012, EXT-115). A copy of a note (a conflict copy of the sync or of a re-import, OWN-017, or the copy of an
/// edited version, EXT-098) is no contact: it would count the name twice and the matching would write its keys into the safety copy. In path order.
pub(crate) fn family_notes(root: &Path, folder: &Path, identity_keys: &[String]) -> Vec<PathBuf> {
    let mut files = Vec::new();
    notes_below(&root.join(folder), 0, &mut files);
    files
        .into_iter()
        .filter(|p| !is_copy_of_a_note(p))
        .filter(|p| {
            let Ok(mut file) = crate::fsutil::open_read(p) else { return false };
            let mut buf = Vec::new();
            if (&mut file).take(READ_BYTES).read_to_end(&mut buf).is_err() {
                return false;
            }
            let values = markdown::front_matter_values(crate::vault::without_mark(&String::from_utf8_lossy(&buf)));
            identity_keys.iter().all(|k| values.iter().any(|(key, v)| key == k && v.iter().any(|x| !x.trim().is_empty())))
        })
        .collect()
}

/// Whether a file is a conflict copy (the names `crate::conflict` knows) of a note that is there.
fn is_conflict_copy(p: &Path) -> bool {
    p.file_name().and_then(|n| crate::conflict::original_of(&n.to_string_lossy())).is_some_and(|(_, original)| p.with_file_name(original).is_file())
}

/// Whether a file is a copy of a note by its name (the names `crate::conflict` knows, and `X (my edit …).md`, EXT-098).
fn is_copy_of_a_note(p: &Path) -> bool {
    p.file_name().is_some_and(|n| {
        let name = n.to_string_lossy();
        name.contains(" (my edit ") || crate::conflict::original_of(&name).is_some()
    })
}

/// A contact note as it was read: its path, the bytes (what a checked write compares with the file), the text they are and the form of the file (a byte order mark or
/// an encoding, #1479: the text has no mark, and a write puts the form back).
struct Read<'a> {
    path: &'a PathBuf,
    bytes: Vec<u8>,
    text: String,
    form: Option<crate::vault::NoteForm>,
}

/// The note at `path` as it is now: None when it is gone. A text that cannot be read as a note is an error that names the file. The form is taken from these bytes, at every
/// read.
fn read_note(path: &PathBuf) -> Result<ReadNote, String> {
    match crate::fsutil::read(path) {
        Ok(bytes) => match crate::vault::decode_note(bytes.clone()) {
            Ok((text, form)) => Ok(Some((bytes, text, form))),
            Err(why) => Err(format!("could not read {}: {why}", path.display())),
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("could not read {}: {e}", path.display())),
    }
}

/// What came of one note ([`settle_note`]).
enum Settled {
    Changed,
    Same,
    /// every try found the note saved by another program again (the note is as that program left it)
    Overtaken,
    /// Shale's reading failed on the text of the note, so it is not written (DATA-034): the words of the refusal
    Refused(String),
}

/// Match the contact note `note` and write it only if it still holds the bytes that were read (`vault::replace_file_bytes`, #1432). When another program
/// saved it in between, its text stays, the note is read again and the matching is made from the **new** text (a name that changed counts as one more of
/// that name in `same`), at most `NOTE_TRIES` times in all. A note that was deleted meanwhile is skipped, not made again. A note that would be changed
/// and holds a text Shale's reading failed on (`failed`, asked for every text that was read) is not written (DATA-034).
fn settle_note(tree: &TreeGuard, root: &Path, own: &Own, note: Read, same: &mut HashMap<String, usize>, failed: &FailedTexts) -> Result<Settled, String> {
    let Read { path, mut bytes, mut text, mut form } = note;
    let rel = path.strip_prefix(root).map_err(|_| format!("{} is not in the vault", path.display()))?;
    for _ in 0..crate::vault::NOTE_TRIES {
        let w = Wanted::from_text(&text);
        let new = apply(&text, &own.find(&w, same.get(&name_key(&w.name)).copied().unwrap_or(0)));
        if new == text {
            return Ok(Settled::Same);
        }
        // (the text as `decode_note` made it, without a byte order mark: what the vault stamps)
        if let Err(why) = failed.refuse(&crate::vault::rel_to_string(rel), &text) {
            return Ok(Settled::Refused(why));
        }
        let out = crate::vault::encode_note(&new, form).map_err(|e| format!("could not write {}: {e}", path.display()))?;
        match crate::vault::replace_file_bytes(tree, root, rel, &bytes, &out) {
            Ok(crate::vault::BytesWrite::Written) => return Ok(Settled::Changed),
            Ok(crate::vault::BytesWrite::Changed { .. }) => {}
            // deleted meanwhile: skipped
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Settled::Same),
            Err(e) => return Err(format!("could not write {}: {e}", path.display())),
        }
        let Some((b, t, f)) = read_note(path)? else { return Ok(Settled::Same) };
        (bytes, text, form) = (b, t, f);
        let key = name_key(&Wanted::from_text(&text).name);
        if key != name_key(&w.name) {
            *same.entry(key).or_default() += 1;
        }
    }
    Ok(Settled::Overtaken)
}

/// Match the contact notes `contacts` (the files of the contacts book, below the vault `root`) with the own address book `own`, and write the result
/// into them (ZAM-065). Only the Zammad notes are written, and only when their keys of the matching change; the own notes are not touched. Every note is
/// replaced only if it still holds the bytes that were read (#1432: the run reads all notes first, so another program may save one before its turn): see
/// [`settle_note`]. A note that is gone is skipped. A note that stays overtaken after the tries, or one whose text is among the `failed` texts
/// (DATA-034), does not stop the others; the run then ends with an error that names it, together with how many notes were changed. Returns how many
/// notes were changed.
pub(crate) fn run(tree: &crate::git::TreeGuard, root: &Path, own: &Own, contacts: &[std::path::PathBuf], failed: &FailedTexts) -> Result<u32, (u32, String)> {
    let mut read: Vec<Read> = Vec::new();
    for p in contacts {
        // (a note that was deleted after it was listed is skipped, like one that is deleted later: `settle_note`)
        if let Some((bytes, text, form)) = read_note(p).map_err(|why| (0, why))? {
            read.push(Read { path: p, bytes, text, form });
        }
    }
    let mut same: HashMap<String, usize> = HashMap::new();
    for n in &read {
        *same.entry(name_key(&Wanted::from_text(&n.text).name)).or_default() += 1;
    }
    let (mut changed, mut refused, mut overtaken) = (0, Vec::new(), Vec::new());
    for n in read {
        let path = n.path;
        match settle_note(tree, root, own, n, &mut same, failed).map_err(|why| (changed, why))? {
            Settled::Changed => changed += 1,
            Settled::Same => {}
            Settled::Overtaken => overtaken.push(path.display().to_string()),
            Settled::Refused(why) => refused.push(why),
        }
    }
    if !overtaken.is_empty() {
        refused.push(format!("could not write {}: another program kept saving it, so it was left as that program saved it", overtaken.join(", ")));
    }
    if refused.is_empty() {
        return Ok(changed);
    }
    Err((changed, format!("{} ({changed} other note(s) were changed)", refused.join("; "))))
}

/// The properties of a note read here (EDIT-485).
pub const PROPERTIES: &[Property] =
    &[Property::new("name", || tr("property-name")), Property::new("id", || tr("property-id")), Property::new("org-user-id", || tr("property-org-user-id")), Property::new("own-contact", || tr("property-own-contact")).holds(Holds::Note)];

#[cfg(test)]
#[path = "matching_tests.rs"]
mod tests;

#[cfg(all(test, unix))]
mod race_tests;
