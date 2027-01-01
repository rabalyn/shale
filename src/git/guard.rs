//! A push that would send personal data is blocked until the person has checked it (#836, SYNC-092, SYNC-095, ZAM-082).
//!
//! What counts as personal data: the files in the folders of Shale's default ignore rules (everything below the addons
//! folder, the address books, and the old source folders of a vault not moved yet, ADDON-019) and the notes of a type that
//! SITE-056 calls private (`email`, `person`, `post`, `zammad-ticket`, …). A saved chat is known by its folder below the addons folder; **a chat note (`chat-*`) outside every private folder is held by its type** (ADDON-039: a vault not moved yet may have its chats anywhere, since no setting names an old chat folder).
//! A note dragged out of the addons folder is held by its type (ADDON-025). A media file that any such private note links is held too,
//! wherever it lies (ADDON-036; the link index decides, not the folder). A file the person turned the rule off for, or that was committed before the rule, would reach
//! the remote with the next push; the sync holds it back (it does not commit it) or, when it is committed already,
//! does not push, and lists it. The person chooses **exclude** (an ignore rule, SYNC-088) or **push anyway (I
//! checked)**; the second is remembered for this version of the file (its git blob id) in `.shale/push-checked.json`,
//! so a change of the file asks again. The check of the committed files that the push would send leaves out a file that the remote's tip already holds with the same content at
//! the same path (#1476, [`unpushed`]); anything else stays.

use super::names;
use super::seen;
use super::trail_file;
use super::*;
use crate::vault::unread_links::{self, UnreadNote};
use std::collections::{BTreeMap, HashMap};

/// Where the checked files are remembered (a synced file of the vault, SYNC-095).
pub const CHECKED: &str = ".shale/push-checked.json";

/// Why a file is held.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Why {
    /// It lies in this folder of the default rules.
    Folder(String),
    /// It is a note of this private type.
    Kind(String),
    /// The text of the note has this kind of personal data on this line (the check of #835, never the value).
    Found(crate::personal_data::Kind, usize),
    /// A private note links this file (ADDON-036); the file lies outside the private folders (`z_media/`, a shared file).
    Linked,
    /// A note cannot be read, so its links are not known, and it may link this file (which is no note): its bytes name it (whatever folder the note is in, the file new
    /// or changed, #1823), or nothing is known of its bytes, or the note lies in a private folder and the file is new in the push and no readable note links it
    /// (#1487). Carries the path of the (first) such note.
    LinkedUnknown(String),
    /// A note of an address book cannot be read (#1544), so its names and addresses were not looked for in this file, which has no other reason to be held; carries
    /// the path of the (first) such note. Not given to the sync's own files ([`of_the_sync`]).
    ContactUnread(String),
    /// It lies below the folder of the trail of private notes and is no file of it (SYNC-226). It cannot be approved.
    NotATrail,
}

impl Why {
    pub fn words(&self) -> String {
        match self {
            Why::Folder(f) => format!("in the folder {f}, which holds personal data"),
            Why::Kind(t) => format!("a note of the type {t}, which holds personal data"),
            Why::Found(crate::personal_data::Kind::Unread, _) => {
                "a file the check could not finish (too big, too many findings, it cannot be read as text such as UTF-16 or a damaged UTF-8 note, it could not be read, or the list of contacts could not be read or is too long), so it is held".to_string()
            }
            Why::Found(k, 0) => format!("a {} in its name or as a whole", k.label()),
            Why::Found(k, line) => format!("a {} on line {line}", k.label()),
            Why::Linked => "linked by a private note, so it counts as private".to_string(),
            Why::LinkedUnknown(note) => format!("the note “{note}” cannot be read, so Shale cannot tell whether it links this file"),
            Why::ContactUnread(note) => format!("the contact note “{note}” cannot be read, so Shale cannot tell whether this file holds that person's name or address"),
            Why::NotATrail => "below the folder of the list of private notes and no file of that list; move it out of the folder".to_string(),
        }
    }
}

/// A file the push would send and the person has not checked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finding {
    /// Vault-relative, with `/`, for a person to read (a name that is not UTF-8 shows U+FFFD).
    pub path: String,
    /// The same path as git has it, lossless (#1475): what is read, held back and found again, and what [`names::key`] makes the key of the list of checked files from, so
    /// a file whose name is not UTF-8 is approved under its own bytes and never on the strength of another name.
    pub at: PathBuf,
    /// The git blob id of the version: what was checked.
    pub blob: String,
    pub why: Why,
    /// It is in a commit that is not pushed yet (an ignore rule cannot keep it out of this push); false: it is held back from the commit.
    pub committed: bool,
}

/// The files the person checked: path to blob id.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Checked(BTreeMap<String, String>);

impl Checked {
    pub fn load(vault: &Path) -> Checked {
        let Ok(text) = crate::fsutil::read_to_string(vault.join(CHECKED)) else { return Checked::default() };
        let map = serde_json::from_str::<serde_json::Value>(&text).ok().and_then(|v| v.get("checked").cloned()).and_then(|v| serde_json::from_value::<BTreeMap<String, String>>(v).ok());
        Checked(map.unwrap_or_default())
    }

    pub fn save(&self, tree: &TreeGuard, vault: &Path) -> Result<(), String> {
        tree.covers(vault).map_err(|e| e.to_string())?;
        let p = vault.join(CHECKED);
        if let Some(d) = p.parent() {
            std::fs::create_dir_all(d).map_err(|e| format!("The list of checked files could not be saved: {e}"))?;
        }
        let text = serde_json::to_string_pretty(&serde_json::json!({ "version": 1, "checked": self.0 })).map_err(|e| e.to_string())?;
        crate::fsutil::write_atomic_in(vault, &p, format!("{text}\n").as_bytes()).map_err(|e| format!("The list of checked files could not be saved: {e}"))
    }

    /// This version of the file was checked.
    pub fn has(&self, path: impl AsRef<Path>, blob: &str) -> bool {
        self.0.get(&names::key(path.as_ref())).is_some_and(|b| b == blob)
    }
}

/// May "Exclude them" write an ignore rule for this file (SYNC-092)? A folder rule works when the folder's name is text, which it always is here; a rule for the file
/// itself needs its name as text: `.gitignore` is text, and a `?` in the place of a byte could exclude another note. Such a file stays held (rename it, or push anyway).
pub fn excludable(f: &Finding) -> bool {
    matches!(f.why, Why::Folder(_)) || (f.why != Why::NotATrail && f.at.to_str().is_some())
}

/// "Push anyway (I checked)": remember these versions of these files (SYNC-095).
pub fn approve(tree: &TreeGuard, vault: &Path, findings: &[Finding]) -> Result<(), String> {
    let mut c = Checked::load(vault);
    // (a name that is not UTF-8 is approved under its own key, `names::key`)
    for f in findings {
        c.0.insert(names::key(&f.at), f.blob.clone());
    }
    c.save(tree, vault)
}

/// Whether `path` lies in `folder` (a vault-relative folder without slashes at the ends).
pub(crate) fn in_folder(path: &str, folder: &str) -> bool {
    // (a folder of the private list may name one file: the record of the downloaded Paperless documents, DMS-063)
    path == folder || path.strip_prefix(folder).is_some_and(|rest| rest.starts_with('/'))
}

/// The note types the push check knows by their type: SITE-056's private types without the chats. A saved chat below the
/// addons folder is known by its folder (SYNC-089); one outside every private folder is held by its `chat-*` type (see `classify`,
/// ADDON-039).
const KINDS: [&str; 6] = ["email", "event", "post", "social-post", "person", "zammad-ticket"];

/// How much of a note the text check reads (SITE-099).
const MAX_SCAN: u64 = crate::limits::MAX_PERSONAL_FILE_BYTES;

/// The known contacts and the linked files of the vault (SITE-100, SYNC-102, ADDON-036), got when the first file needs them ([`seen::index`]: from one opening of the vault,
/// or the list of before when nothing it was made from changed).
struct Lazy<'a> {
    cell: std::cell::OnceCell<Option<std::sync::Arc<seen::Index>>>,
    vault: &'a Path,
    folders: &'a [String],
    source: Source<'a>,
}

/// Where the index comes from: [`seen::index`] for the sync, [`seen::current`] for a snapshot (SYNC-246).
pub(super) type Source<'a> = &'a dyn Fn(&Path, &[String]) -> Option<std::sync::Arc<seen::Index>>;

impl Lazy<'_> {
    fn index(&self) -> Option<&seen::Index> {
        self.cell.get_or_init(|| (self.source)(self.vault, self.folders)).as_deref()
    }

    /// The known contacts, or None when the vault cannot be opened: the check is then not complete, and the push is held (SYNC-102), never let through.
    /// A list that was cut at its limit, or that has notes that cannot be read, is given as it is: [`list_reason`] holds the files that nothing else holds (#1544).
    fn known(&self) -> Option<&crate::personal_data::Known> {
        self.index().map(|i| &i.known)
    }
}

/// Whether a path has a component that starts with a dot (`.gitattributes`, `.gitignore`, `.shale/…`, the sync's own files): `walk` skips every such name, so no note links it.
fn dotted(p: &Path) -> bool {
    p.components().any(|c| c.as_os_str().to_string_lossy().starts_with('.'))
}

/// Whether a path is one that Shale itself writes into the vault for the sync: below `.shale/`, or a `.gitignore` or `.gitattributes`. A hidden folder of the person is not.
fn of_the_sync(p: &Path) -> bool {
    p.starts_with(".shale") || p.file_name().is_some_and(|n| n == super::ignore::FILE || n == super::lfs::ATTRIBUTES)
}

/// The last reason a file is held, when nothing else holds it (#1544, SYNC-102): the list of known contacts is not whole, so the file may hold a name or an address that
/// was not looked for. The list was cut at its limit: `Found(Unread, 0)`; notes of an address book cannot be read: [`Why::ContactUnread`] with the first one. The sync's own files
/// ([`of_the_sync`]) are exempt: `.shale/push-checked.json` is synced and rewritten by every "Push anyway", and `.gitignore` by "Exclude them", so holding them would hold a file for ever (the
/// `.gitignore` is still looked into for names by `classify`; the list of the checked files is left out in `findings`).
fn list_reason(known: &Lazy, p: &Path) -> Option<Why> {
    let k = known.known()?;
    if of_the_sync(p) {
        return None;
    }
    if k.truncated {
        return Some(Why::Found(crate::personal_data::Kind::Unread, 0));
    }
    k.unread.first().map(|note| Why::ContactUnread(note.clone()))
}

/// The private type of a note (one of [`KINDS`]) that its text names (the front matter only; the text is the decoded note, #1487).
pub(crate) fn private_type(text: &str) -> Option<String> {
    crate::note_types::type_value(text).filter(|t| KINDS.contains(&t.as_str()))
}

/// The type `kind` (the `type:` value) of the note at `path` when the check holds such a note by its type: one of [`KINDS`], or a saved
/// chat (`chat-*`, ADDON-039) that is not below the addons folder. The one rule of the push check and of the private part of the
/// session state (SYNC-231).
pub(crate) fn held_type(kind: Option<String>, path: &str, addons: &str) -> Option<String> {
    kind.filter(|t| KINDS.contains(&t.as_str()) || (t.starts_with("chat-") && !in_folder(path, addons)))
}

/// The first thing that the check of #835 finds in the text of the file at `path` (SITE-090, ZAM-082, SYNC-102), with the known
/// contacts; the folders and the note types are not looked at. Also the rule for a text of the session state (SYNC-231).
pub(crate) fn text_finding(path: &str, text: String, contacts: &crate::personal_data::Known) -> Option<Why> {
    crate::personal_data::scan_files_with(&[crate::personal_data::ScanFile::text(path, text)], &[], contacts, &mut |_| true)
        .unwrap_or_default()
        .into_iter()
        .find(|f| f.kind != crate::personal_data::Kind::ImportedNote)
        .map(|f| Why::Found(f.kind, f.line))
}

/// What the link index says about the private notes (ADDON-036, #1487). Only files that are no note are asked for, so only those are kept.
pub(super) struct Links {
    /// the files that a readable private note links (a note in one of the private folders, or of a private type): the link index decides, so the file may lie anywhere
    private: std::collections::BTreeSet<PathBuf>,
    /// the files that any readable note links
    readable: std::collections::BTreeSet<PathBuf>,
    /// the notes in a private folder that cannot be read, so their links are not known (sorted)
    unreadable_private: Vec<String>,
    /// every note that cannot be read, whatever its folder (sorted by name, #1823). What it may link is **not kept here**: its file is read by each check that needs it
    /// ([`named_by_unreadable`]), so the list of [`seen`] cannot go stale when the file changes
    unreadable: Vec<PathBuf>,
}

impl Links {
    pub(super) fn of(index: &crate::vault::Vault, folders: &[String]) -> Links {
        let notes = index.notes.iter().filter(|(p, _)| !index.is_shadow_copy(p));
        Links::from_notes(notes.map(|(p, n)| (p.as_path(), private_type(&n.text).is_some(), &**n)), folders)
    }

    /// The links of `notes` `(path, is of a private type, index entry)`, conflict copies left out by the caller; no text is read.
    pub(super) fn from_notes<'a>(notes: impl Iterator<Item = (&'a Path, bool, &'a crate::vault::NoteIndex)>, folders: &[String]) -> Links {
        let mut links = Links { private: Default::default(), readable: Default::default(), unreadable_private: vec![], unreadable: vec![] };
        for (src, typed, note) in notes {
            let name = crate::vault::rel_to_string(src);
            let in_folder = in_any_folder(&name, folders);
            if note.unreadable.is_some() {
                links.unreadable.push(src.to_path_buf());
                if in_folder {
                    links.unreadable_private.push(name);
                }
            }
            for to in note.resolved.iter().flatten().filter(|r| *r != src && no_note(r)) {
                if typed || in_folder {
                    links.private.insert(to.clone());
                }
                links.readable.insert(to.clone());
            }
        }
        links.unreadable_private.sort();
        links.unreadable.sort_by_cached_key(|p| crate::vault::rel_to_string(p));
        links
    }
}

/// The files of `files` that a note which cannot be read may link (#1823): the key of the file name, with the first of these notes by name. Each note is read
/// once and its texts are gone through once for all the names. A note that is gone meanwhile links nothing; one that cannot be read at all or is larger than
/// the check reads may link every file, since nothing is known of its links.
fn named_by_unreadable(vault: &Path, notes: &[PathBuf], files: &[Changed]) -> HashMap<String, String> {
    let keys: Vec<String> = files.iter().filter(|(p, _, _)| no_note(p) && !dotted(p)).map(|(p, _, _)| unread_links::file_key(p)).collect();
    let names: Vec<&str> = keys.iter().map(String::as_str).collect();
    let mut named = HashMap::new();
    for rel in notes {
        let linked: Vec<&str> = match UnreadNote::read(&vault.join(rel), Some(MAX_SCAN)) {
            Ok(None) => continue,
            Ok(Some(note)) => note.may_link(&names).into_iter().collect(),
            Err(_) => names.clone(),
        };
        let note = crate::vault::rel_to_string(rel);
        for name in linked {
            named.entry(name.to_string()).or_insert_with(|| note.clone());
        }
    }
    named
}

fn no_note(p: &Path) -> bool {
    !names::show(p).to_ascii_lowercase().ends_with(".md")
}

fn in_any_folder(path: &str, folders: &[String]) -> bool {
    folders.iter().any(|f| in_folder(path, f))
}

/// Why `path` looks like personal data, or None. **The one place of the personal-data check:** the folders, the note types of
/// SITE-056 and the check of #835 (what the text of a note says, `personal_data::scan_files_with`, SYNC-092).
/// What a file is judged with: git, the vault, the private folders and the known contacts.
struct Judge<'a> {
    git: &'a Git,
    vault: &'a Path,
    folders: &'a [String],
    known: &'a Lazy<'a>,
}

/// `path` is the name for judging by its text (folders, the extension); `at` is the file itself.
fn classify(j: &Judge, addons: &str, path: &str, at: &Path, blob: &str, committed: bool) -> Option<Why> {
    let Judge { git, vault, folders, known } = *j;
    if let Some(f) = folders.iter().find(|f| in_folder(path, f)) {
        return Some(Why::Folder(f.clone()));
    }
    // (the list of contacts, cut or with notes that cannot be read, is used all the same; `list_reason` holds a file that nothing else holds)
    let Some(contacts) = known.known() else { return Some(Why::Found(crate::personal_data::Kind::Unread, 0)) };
    let is_md = path.to_ascii_lowercase().ends_with(".md");
    if !is_md && !crate::personal_data::is_text_name(Path::new(path)) {
        // a picture, a PDF or another file that is no text is not looked into; its name is (SYNC-102)
        let named = crate::personal_data::scan_files_with(&[crate::personal_data::ScanFile::other(path, 0)], &[], contacts, &mut |_| true).unwrap_or_default();
        return named.into_iter().next().map(|f| Why::Found(f.kind, f.line));
    }
    // a file that cannot be read, or not as text, was not looked into: it is held, never let through (SYNC-102, #1487)
    let unread = || Some(Why::Found(crate::personal_data::Kind::Unread, 0));
    // the version that is pushed is the blob, whatever the file on disk is now
    let bytes = if committed {
        match git.ok(vault, args!["cat-file", "blob", blob]) {
            Ok(o) => o.stdout,
            Err(_) => return unread(),
        }
    } else {
        let mut buf = Vec::new();
        let read = crate::fsutil::open_read(vault.join(at)).and_then(|f| std::io::Read::read_to_end(&mut std::io::Read::take(f, MAX_SCAN + 1), &mut buf));
        if read.is_err() {
            return unread();
        }
        buf
    };
    if bytes.len() as u64 > MAX_SCAN {
        return unread();
    }
    // the text as the vault reads it (UTF-8, Windows-1252 and the other single-byte sets, UTF-16 of a file that is no note); what it cannot read is not looked into
    let Ok(text) = crate::personal_data::file_text(path, &bytes) else { return unread() };
    if !is_md {
        return text_finding(path, text, contacts);
    }
    // (the folders were looked at first: a chat note that gets here lies outside them, in a vault not moved yet, ADDON-039; one below
    // the addons folder whose rule the person turned off is synced on purpose, CHAT-443, CHAT-448, so only the private types hold it there)
    if let Some(t) = held_type(crate::note_types::type_value(&text), path, addons) {
        return Some(Why::Kind(t));
    }
    // the check of #835 (SITE-090, ZAM-082): what the text says, locally; the first finding is named by kind and line
    text_finding(path, text, contacts)
}

/// A file the push would send: its path, the git blob id of the version, and whether the file is new in this push (the remote does not have it: status A, not M).
pub type Changed = (PathBuf, String, bool);

/// The files of a raw diff (`git diff --raw -z --no-abbrev`): added and changed ones.
fn parse_raw(out: &[u8]) -> Result<Vec<Changed>, String> {
    let mut v = vec![];
    let mut it = out.split(|b| *b == 0).filter(|s| !s.is_empty());
    while let (Some(meta), Some(path)) = (it.next(), it.next()) {
        let meta = String::from_utf8_lossy(meta);
        let fields: Vec<&str> = meta.trim_start_matches(':').split_whitespace().collect();
        // old mode, new mode, old blob, new blob, status; a submodule (160000) has no blob to read
        if let [_, new_mode, _, blob, status] = fields[..] {
            if new_mode != "160000" {
                v.push((names::path_of(path)?, blob.to_string(), status.starts_with('A')));
            }
        }
    }
    Ok(v)
}

/// The files of the combined raw diff of merge commits (`log --merges -c --raw -z --no-abbrev`): those that differ from every parent, with the version of the merge.
fn parse_merged(out: &[u8]) -> Result<Vec<Changed>, String> {
    let unreadable = || "git's list of what the merge commits changed could not be read, so nothing was sent".to_string();
    let mut v = vec![];
    let mut it = out.split(|b| *b == 0).filter(|s| !s.is_empty());
    while let (Some(meta), Some(path)) = (it.next(), it.next()) {
        let meta = String::from_utf8_lossy(meta);
        let meta = meta.trim_start();
        let parents = meta.chars().take_while(|c| *c == ':').count();
        let fields: Vec<&str> = meta.trim_start_matches(':').split_whitespace().collect();
        // a mode per parent and the result's, the same of the blobs, then the status letters
        if parents == 0 || fields.len() != 2 * (parents + 1) + 1 {
            return Err(unreadable());
        }
        let (mode, blob, status) = (fields[parents], fields[2 * parents + 1], fields[2 * parents + 2]);
        if mode != "160000" && mode != "000000" {
            v.push((names::path_of(path)?, blob.to_string(), status.chars().all(|c| c == 'A')));
        }
    }
    Ok(v)
}

/// The files staged for the next commit.
pub fn staged(git: &Git, vault: &Path) -> Result<Vec<Changed>, String> {
    let o = git.ok(vault, args!["diff", "--cached", "--raw", "-z", "--no-abbrev", "--no-renames", "--diff-filter=AM"])?;
    parse_raw(&o.stdout)
}

/// Every version of a file that the commits the remote does not have add or change (`log --raw` over `base..HEAD`, all
/// of the history when the remote has no branch). A file that a later commit deleted or changed is listed with the
/// version that is pushed, because the push sends every commit, not only the last tree. What a merge commit itself brings in (a resolved text) is listed too,
/// unless one of the other commits or the remote's tip already holds that very content. `tip` is the commit that will be pushed (SYNC-236).
///
/// **What the remote's tip already has is left out (#1476):** when `base` is given, a version whose path and blob id are exactly an entry (a blob, no submodule) of the tip's tree is not listed,
/// because the push sends the remote nothing it does not hold (a bad merge of an older device deleted a private note, the sync brought it back as it was, and the person approved
/// it long ago). Only the same object at the same path is left out: the same text at another path, another text at the same path and a version that is not the tip's stay listed, and
/// every version of the commits is judged by itself (private text in one commit and the tip's text again in the next: the first stays). The paths are compared as bytes (SYNC-140), never as shown.
/// The third field (new) is worked out from the full list before anything is left out. When the tip's tree cannot be read or parsed nothing is left out and no error is given: the
/// list is then the one of before, so the check is never weaker than it was.
pub fn unpushed(git: &Git, vault: &Path, base: Option<&str>, tip: &str) -> Result<Vec<Changed>, String> {
    let range = base.map_or_else(|| tip.to_string(), |b| format!("{b}..{tip}"));
    let o = git.ok(vault, args!["log", "--no-merges", "--format=", "--raw", "-z", "--no-abbrev", "--no-renames", "--diff-filter=AM", range.as_str()])?;
    let mut v = parse_raw(&o.stdout)?;
    let m = git.ok(vault, args!["log", "--merges", "-c", "--format=", "--raw", "-z", "--no-abbrev", "--no-renames", range.as_str()])?;
    let sent: std::collections::HashSet<String> = v.iter().map(|(_, blob, _)| blob.clone()).collect();
    v.extend(parse_merged(&m.stdout)?.into_iter().filter(|(_, blob, _)| !sent.contains(blob)));
    // a file one of these commits adds is new in this push, every version of it, also one that a later commit changed (the remote does not have the file)
    let added: std::collections::HashSet<PathBuf> = v.iter().filter(|(_, _, new)| *new).map(|(p, _, _)| p.clone()).collect();
    for (p, _, new) in &mut v {
        *new = added.contains(p);
    }
    v.sort();
    v.dedup();
    // (#1476) what the tip holds as it is does not go to the remote; a tree that cannot be read leaves the list whole (the check stays as strict as before)
    if let Some(tip) = base.filter(|_| !v.is_empty()) {
        if let Ok(at_tip) = super::incoming::tree_entries(git, vault, tip) {
            v.retain(|(p, blob, _)| !at_tip.get(p).is_some_and(|(mode, oid)| mode != "160000" && oid == blob));
        }
    }
    Ok(v)
}

/// Of these files, those that look like personal data and that the person has not checked at this version.
pub fn findings(git: &Git, vault: &Path, folders: &[String], files: &[Changed], committed: bool) -> Vec<Finding> {
    findings_from(&seen::index, git, vault, folders, files, committed)
}

/// [`findings`] with the index from `source`.
pub(super) fn findings_from(source: Source, git: &Git, vault: &Path, folders: &[String], files: &[Changed], committed: bool) -> Vec<Finding> {
    let checked = Checked::load(vault);
    let known = Lazy { cell: std::cell::OnceCell::new(), vault, folders, source };
    let judge = Judge { git, vault, folders, known: &known };
    // the vault's addons folder, read once and only when a note is looked at (ADDON-039)
    let addons = std::cell::OnceCell::new();
    let addons_folder =
        || -> String { addons.get_or_init(|| crate::addons::path::check_addons_name(&crate::vault_state::VaultData::load(vault).0.settings.addons_folder).map(|p| crate::vault::rel_to_string(p.as_path())).unwrap_or_default()).clone() };
    // (a media file a private note links, ADDON-036)
    let index = || known.index().map(|i| &i.links);
    let linked = |p: &Path| no_note(p) && index().is_some_and(|l| l.private.contains(p));
    // a note that cannot be read may link this file
    let unread = std::cell::OnceCell::new();
    let maybe_linked = |p: &Path, new: bool| -> Option<Why> {
        // a dotted path is never in the vault's index (`walk` skips every such name), so no note can link it
        if !no_note(p) || dotted(p) {
            return None;
        }
        let l = index()?;
        // (#1823) any such note, by what its file says: the file new or changed, linked by a readable note or not
        let named = unread.get_or_init(|| named_by_unreadable(vault, &l.unreadable, files)).get(&unread_links::file_key(p));
        // (#1487) and a private one, whose bytes may not show the name, may link any new file that no readable note links
        let note = match named {
            Some(note) => note,
            None => l.unreadable_private.first().filter(|_| new && !l.readable.contains(p))?,
        };
        Some(Why::LinkedUnknown(note.clone()))
    };
    files
        .iter()
        // (an approval does not count below the trail's folder, SYNC-226)
        .filter(|(p, b, _)| trail_file::below(p) || !checked.has(p, b))
        // the list of the checked files is the sync's own and is rewritten by every approval, so it could never be checked itself: it holds the paths of files that were
        // approved to go, a known contact's name in one of them is no news (the file is pushed with that name), and holding it would hold every later push for ever
        .filter(|(p, _, _)| p.as_path() != Path::new(CHECKED))
        .filter_map(|(p, b, new)| {
            let shown = names::show(p);
            // a file of the trail is judged by its shape alone: it is cipher text (SYNC-226)
            let why = if trail_file::below(p) {
                trail_reason(git, vault, p, b)
            } else {
                classify(&judge, &addons_folder(), &shown, p, b, committed).or_else(|| linked(p).then_some(Why::Linked)).or_else(|| maybe_linked(p, *new)).or_else(|| list_reason(&known, p))
            };
            why.map(|why| Finding { path: shown, at: p.clone(), blob: b.clone(), why, committed })
        })
        .collect()
}

/// Why a file below the trail's folder is held: it is not a file of the trail, or cannot be read.
fn trail_reason(git: &Git, vault: &Path, path: &Path, blob: &str) -> Option<Why> {
    let one = git.ok(vault, args!["cat-file", "blob", blob]).is_ok_and(|o| trail_file::is_one(path, &o.stdout));
    (!one).then_some(Why::NotATrail)
}

/// Take staged files out of the next commit again (they stay in the working tree).
pub fn hold_back(git: &Git, vault: &Path, held: &[Finding]) -> Result<(), String> {
    if held.is_empty() {
        return Ok(());
    }
    let mut a: Vec<OsString> = ["reset", "--quiet", "--"].iter().map(OsString::from).collect();
    a.extend(held.iter().map(|f| names::literal(&f.at)));
    let a: Vec<&OsStr> = a.iter().map(OsString::as_os_str).collect();
    git.ok(vault, &a).map(|_| ())
}

/// The sentence the sync says when files stay here and the rest was sent (SYNC-236).
pub fn kept_here(files: usize) -> String {
    format!("{files} file(s) that may hold personal data stay on this computer until you check them (Settings → Add-ons → Sync)")
}

/// The sentence the sync says when it did not push (SYNC-092).
pub fn summary(blocked: &[Finding]) -> String {
    format!("push held back: {} file(s) that may hold personal data wait for your check (Settings → Add-ons → Sync)", blocked.len())
}
