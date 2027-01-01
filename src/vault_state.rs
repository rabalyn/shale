//! Versioned JSON settings files, and the per-vault files in `<vault>/.shale/`
//! (ADR-0005; CFG-004, CFG-006…CFG-008).
//!
//! - `settings.json`: vault settings that travel with the vault (people folder, git sync).
//! - `state.json`: session state that may be lost (open tabs, last import folder, recent tags).
//!
//! Every file carries `"version": N`. Loading runs the migration steps in order on the raw
//! JSON; fields this program does not know are kept and written back. A file that cannot be
//! parsed is kept as `<name>.broken-<date>`; a file from a newer Shale is used but never
//! overwritten; a file that cannot be read is never overwritten either.

use crate::git::TreeGuard;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// A JSON settings file with a format version and explicit migrations.
pub trait Versioned: Serialize + DeserializeOwned + Default {
    /// The version this program writes.
    const CURRENT: u64;
    /// What the file is, for messages ("vault settings").
    const WHAT: &'static str;
    /// Migrate the raw JSON one step, from version `from` to `from + 1`. Version 0 is a file
    /// without a `"version"` field.
    fn step(json: &mut Map<String, Value>, from: u64);
}

/// A loaded file and whether it may be written back.
#[derive(Debug)]
pub struct Loaded<T> {
    pub value: T,
    /// false for a file from a newer Shale or one that could not be read: never overwritten.
    pub writable: bool,
    /// The file was there (missing files start from defaults).
    pub existed: bool,
    /// Something the user should be told.
    pub problem: Option<String>,
    /// The bytes the value was read from (None: no file, or it could not be read): the stamp a later save compares
    /// the file with (CFG-014).
    pub bytes: Option<Vec<u8>>,
}

/// Load a versioned file. Never fails: problems come back in `problem`.
pub fn load<T: Versioned>(path: &Path) -> Loaded<T> {
    load_with(path, decode_json)
}

/// Turns the bytes of a settings file into the map of its fields: JSON for the files of a
/// vault, TOML for the global settings (CFG-009).
pub type Decode = fn(&[u8]) -> Result<Map<String, Value>, String>;

fn decode_json(bytes: &[u8]) -> Result<Map<String, Value>, String> {
    match serde_json::from_slice(bytes).map_err(|e| e.to_string())? {
        Value::Object(map) => Ok(map),
        _ => Err("not a JSON object".into()),
    }
}

/// `load` for a file in another format.
pub fn load_with<T: Versioned>(path: &Path, decode: Decode) -> Loaded<T> {
    load_inner(None, path, decode)
}

/// [`load`] for a caller that holds the lock of the vault's files already (the lock is not re-entrant).
pub fn load_held<T: Versioned>(tree: &TreeGuard, path: &Path) -> Loaded<T> {
    load_inner(Some(tree), path, decode_json)
}

/// The vault a file of a `.shale` folder is in; none for a file outside every vault.
fn vault_of(path: &Path) -> Option<&Path> {
    path.ancestors().find(|a| a.file_name().is_some_and(|n| n == ".shale")).and_then(Path::parent)
}

/// The damaged files of a vault that could not be set aside yet, because the files of the vault were busy when they were read, with the bytes that were read
/// (SYNC-166): nothing is written over one before it was kept under another name.
static DAMAGED: std::sync::Mutex<Vec<(PathBuf, Vec<u8>)>> = std::sync::Mutex::new(Vec::new());

fn damaged(path: &Path) -> Option<Vec<u8>> {
    DAMAGED.lock().unwrap_or_else(std::sync::PoisonError::into_inner).iter().find(|(p, _)| p == path).map(|(_, b)| b.clone())
}

/// Remember (`Some`) or forget (`None`) that the file at `path` still has to be set aside.
fn set_damaged(path: &Path, bytes: Option<&[u8]>) {
    let mut list = DAMAGED.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    list.retain(|(p, _)| p != path);
    if let Some(b) = bytes {
        list.push((path.to_path_buf(), b.to_vec()));
    }
}

/// What became of a damaged file that was to be set aside.
#[derive(Debug)]
enum Aside {
    Kept(PathBuf),
    /// The file does not hold the bytes that were found damaged any more (or is gone): it is not touched.
    Changed,
    Failed(std::io::Error),
}

/// Keep the damaged file of a vault under another name, under the lock of its files and only while it still holds the bytes `seen` (SYNC-166): a file
/// that another program or a sync put there meanwhile is never moved.
fn set_aside(tree: &TreeGuard, path: &Path, seen: &[u8]) -> Aside {
    if let Err(e) = vault_of(path).map_or(Ok(()), |root| tree.covers(root)) {
        return Aside::Failed(e);
    }
    match crate::fsutil::read(path) {
        Ok(now) if now == seen => {
            let kept = crate::fsutil::broken_name(path);
            match crate::fsutil::rename_noreplace(path, &kept) {
                Ok(()) => Aside::Kept(kept),
                Err(e) => Aside::Failed(e),
            }
        }
        Ok(_) => Aside::Changed,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Aside::Changed,
        Err(e) => Aside::Failed(e),
    }
}

/// [`set_aside`] for a file outside every vault, which no lock guards.
fn set_aside_outside(path: &Path) -> Aside {
    let kept = crate::fsutil::broken_name(path);
    match crate::fsutil::rename_noreplace(path, &kept) {
        Ok(()) => Aside::Kept(kept),
        Err(e) => Aside::Failed(e),
    }
}

/// Before a write of `path`: a damaged file that is still there is set aside first. An error when it cannot be now, or when the file was replaced since
/// it was read: then what is in memory is not of this file, and it is read again before it is written.
fn clear_damaged(path: &Path) -> std::io::Result<()> {
    let (Some(seen), Some(root)) = (damaged(path), vault_of(path)) else { return Ok(()) };
    let tree = crate::git::TreeLock::for_vault(root).try_hold().ok_or_else(|| std::io::Error::other(crate::i18n::tr("templates-tree-busy")))?;
    match set_aside(&tree, path, &seen) {
        Aside::Kept(kept) => {
            tracing::warn!("the damaged file {} was kept as {}", path.display(), kept.display());
            set_damaged(path, None);
            Ok(())
        }
        Aside::Changed => Err(std::io::Error::other(format!("{} was replaced since it was read; it is not written over", path.display()))),
        Aside::Failed(e) => Err(e),
    }
}

fn load_inner<T: Versioned>(tree: Option<&TreeGuard>, path: &Path, decode: Decode) -> Loaded<T> {
    let bytes = match crate::fsutil::read(path) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            set_damaged(path, None);
            return Loaded { value: T::default(), writable: true, existed: false, problem: None, bytes: None };
        }
        Err(e) => return Loaded { value: T::default(), writable: false, existed: true, problem: Some(format!("The {} ({}) could not be read, so defaults are used and the file is left alone: {e}", T::WHAT, path.display())), bytes: None },
    };
    let why = match parse_with::<T>(&bytes, decode) {
        Ok((value, newer)) => {
            set_damaged(path, None);
            let problem = newer.then(|| format!("The {} ({}) were written by a newer Shale. They are used as far as this version understands them, and not changed.", T::WHAT, path.display()));
            return Loaded { value, writable: !newer, existed: true, problem, bytes: Some(bytes) };
        }
        Err(why) => why,
    };
    // a file of a newer Shale that this one cannot read (a field of another type) is never renamed or replaced (CFG-014)
    if is_newer(&bytes, decode, T::CURRENT) {
        set_damaged(path, None);
        return Loaded {
            value: T::default(),
            writable: false,
            existed: true,
            problem: Some(format!("The {} ({}) were written by a newer Shale and cannot be read by this one ({why}). Defaults are used and the file is left alone.", T::WHAT, path.display())),
            bytes: Some(bytes),
        };
    }
    let aside = match (vault_of(path), tree) {
        (None, _) => Some(set_aside_outside(path)),
        (Some(_), Some(tree)) => Some(set_aside(tree, path, &bytes)),
        // never waited for: this runs on the window's thread too
        (Some(root), None) => crate::git::TreeLock::for_vault(root).try_hold().map(|tree| set_aside(&tree, path, &bytes)),
    };
    match aside {
        Some(Aside::Kept(kept)) => {
            set_damaged(path, None);
            Loaded { value: T::default(), writable: true, existed: false, problem: Some(format!("The {} could not be loaded ({why}). The file was kept as {} and defaults are used.", T::WHAT, kept.display())), bytes: None }
        }
        // replaced between the read and the lock: what is there now is read
        Some(Aside::Changed) => load_inner(tree, path, decode),
        Some(Aside::Failed(e)) => {
            Loaded { value: T::default(), writable: false, existed: true, problem: Some(format!("The {} could not be loaded ({why}) nor set aside ({e}); defaults are used and the file is left alone.", T::WHAT)), bytes: Some(bytes) }
        }
        None => {
            set_damaged(path, Some(&bytes));
            let problem = format!("The {} could not be loaded ({why}); defaults are used. The files of the vault are busy, so the file stays where it is and is kept under another name before anything is written over it.", T::WHAT);
            Loaded { value: T::default(), writable: true, existed: true, problem: Some(problem), bytes: Some(bytes) }
        }
    }
}

/// Whether the file says it is of a version after `current`.
fn is_newer(bytes: &[u8], decode: Decode, current: u64) -> bool {
    decode(bytes).ok().and_then(|m| m.get("version").and_then(Value::as_u64)).is_some_and(|v| v > current)
}

/// Parse and migrate. Ok((value, newer)) where `newer` = written by a newer version.
pub fn parse<T: Versioned>(bytes: &[u8]) -> Result<(T, bool), String> {
    parse_with(bytes, decode_json)
}

/// `parse` for a file in another format.
pub fn parse_with<T: Versioned>(bytes: &[u8], decode: Decode) -> Result<(T, bool), String> {
    let mut map = decode(bytes)?;
    let version = match map.get("version") {
        None => 0,
        Some(v) => v.as_u64().ok_or("\"version\" is not a number")?,
    };
    if version > T::CURRENT {
        let value = serde_json::from_value(Value::Object(map)).map_err(|e| e.to_string())?;
        return Ok((value, true));
    }
    for from in version..T::CURRENT {
        T::step(&mut map, from);
    }
    map.insert("version".into(), Value::from(T::CURRENT));
    let value = serde_json::from_value(Value::Object(map)).map_err(|e| e.to_string())?;
    Ok((value, false))
}

/// The JSON a value is saved as.
pub fn to_bytes<T: Serialize>(value: &T) -> Vec<u8> {
    let mut s = serde_json::to_string_pretty(value).unwrap_or_default();
    s.push('\n');
    s.into_bytes()
}

/// Save atomically if `writable` and the content differs from the file (so an unchanged vault
/// gives git sync nothing to commit). Returns whether the file was written.
pub fn save<T: Serialize>(path: &Path, value: &T, writable: bool) -> std::io::Result<bool> {
    save_as(path, value, writable, false)
}

/// [`save`] for a file only the owner may read, in a folder only the owner may enter (the undo
/// history holds note text, SEC-048). `root` is the vault the file is in: a link at the file, or in a
/// folder of its path below `root`, is an error and nothing is written through it (SEC-047).
pub fn save_private<T: Serialize>(root: &Path, path: &Path, value: &T, writable: bool) -> std::io::Result<bool> {
    if writable {
        crate::device_local::write_path(root, path)?;
    }
    save_as(path, value, writable, true)
}

fn save_as<T: Serialize>(path: &Path, value: &T, writable: bool, private: bool) -> std::io::Result<bool> {
    if !writable {
        return Ok(false);
    }
    let bytes = to_bytes(value);
    if crate::fsutil::read(path).map(|old| old == bytes).unwrap_or(false) {
        return Ok(false);
    }
    clear_damaged(path)?;
    if let Some(dir) = path.parent() {
        crate::fsutil::make_state_dirs(dir)?;
        if private {
            crate::fsutil::ensure_private_dir(dir)?;
        }
    }
    if private {
        crate::fsutil::write_atomic_private(path, &bytes)?;
    } else {
        crate::fsutil::write_atomic(path, &bytes)?;
    }
    Ok(true)
}

/// `name.<what>-YYYY-MM-DD-HHMMSS` next to the file (a number is added if that is taken). (`fsutil::broken_name` is the same with `broken`.)
pub fn aside_name(path: &Path, what: &str) -> PathBuf {
    let stamp = crate::fsutil::broken_stamp();
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let mut out = path.with_file_name(format!("{name}.{what}-{stamp}"));
    let mut n = 1;
    while std::fs::symlink_metadata(&out).is_ok() {
        out = path.with_file_name(format!("{name}.{what}-{stamp}-{n}"));
        n += 1;
    }
    out
}

/// Keep `bytes`, a version of the file `path` that is not replaced but must not be lost, as `<name>.conflict-<date>` beside it, **once per version**
/// (CFG-094, CFG-097, #1534): a file beside `path` whose name starts with `<name>.conflict-`, a regular file (no link) of the same length with the same
/// bytes is that copy already, and its path is returned and none is made. A save that fails after the copy was made, and is tried again, so makes no
/// second copy; the helper keeps no state, so it holds across a restart too. A candidate that cannot be read only means "not this one". `private`: a copy that
/// may hold secrets (the settings file `config.toml`) is owner-only. Never over a file (`aside_name` picks a free name).
pub fn keep_copy(path: &Path, bytes: &[u8], private: bool) -> std::io::Result<PathBuf> {
    if let Some(found) = find_copy(path, bytes) {
        return Ok(found);
    }
    let copy = aside_name(path, "conflict");
    if private {
        crate::fsutil::create_new_private(&copy, bytes)?;
    } else {
        crate::fsutil::create_new(&copy, bytes)?;
    }
    Ok(copy)
}

/// The copy [`keep_copy`] made of `bytes` before, the first by name when there are several.
fn find_copy(path: &Path, bytes: &[u8]) -> Option<PathBuf> {
    let (dir, name) = (path.parent()?, path.file_name()?.to_string_lossy().into_owned());
    let prefix = format!("{name}.conflict-");
    let mut found: Vec<PathBuf> = std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with(&prefix))
        .map(|e| e.path())
        .filter(|p| std::fs::symlink_metadata(p).is_ok_and(|m| m.file_type().is_file() && m.len() == bytes.len() as u64))
        .filter(|p| crate::fsutil::read(p).is_ok_and(|b| b == bytes))
        .collect();
    found.sort();
    found.into_iter().next()
}

// ---------------------------------------------------------------------------------------------
// The vault's own files

/// When the files stored in Git LFS are downloaded (`sync.lfs_download`, SYNC-020).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum LfsDownload {
    /// A file is downloaded when it is played or shown and the person asks for it.
    #[default]
    OnDemand,
    /// Every file still a pointer is downloaded after every successful sync.
    Always,
    /// A value this Shale does not know (written by a newer one): it acts as `OnDemand`, and is
    /// written back as it was until the person changes the setting (CFG-007).
    Other(String),
}

impl Serialize for LfsDownload {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(match self {
            LfsDownload::OnDemand => "on_demand",
            LfsDownload::Always => "always",
            LfsDownload::Other(v) => v,
        })
    }
}

impl<'de> Deserialize<'de> for LfsDownload {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Ok(match String::deserialize(d)?.as_str() {
            "on_demand" => LfsDownload::OnDemand,
            "always" => LfsDownload::Always,
            other => LfsDownload::Other(other.to_string()),
        })
    }
}

/// Git sync settings of a vault (ADR-0008, SYNC-015).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct SyncSettings {
    /// Sync automatically when the vault is a git repository.
    pub enabled: bool,
    /// Minutes between automatic syncs (at least 1).
    pub interval_minutes: u32,
    /// Put in front of every commit message, as written.
    pub commit_prefix: String,
    /// Put after every commit message, as written.
    pub commit_suffix: String,
    /// Download the files Git LFS holds on demand (default) or after every sync (SYNC-020).
    pub lfs_download: LfsDownload,
    #[serde(flatten)]
    pub other: Map<String, Value>,
}

impl Default for SyncSettings {
    fn default() -> Self {
        SyncSettings { enabled: true, interval_minutes: 5, commit_prefix: String::new(), commit_suffix: String::new(), lfs_download: LfsDownload::default(), other: Map::new() }
    }
}

impl SyncSettings {
    pub fn interval(&self) -> std::time::Duration {
        std::time::Duration::from_secs(u64::from(self.interval_minutes.max(1)) * 60)
    }
}

/// The publishing rules of a vault (SITE-051…SITE-057, SITE-052): which notes go on the Hugo site
/// and where it is pushed. Off by default; a vault that never published has no `publish` key.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct PublishSettings {
    /// The switch of the vault (SITE-051).
    pub enabled: bool,
    /// Include rule: all notes (but the private types, SITE-056).
    pub all_notes: bool,
    /// Include rule: the notes in these vault folders and their subfolders.
    pub include_folders: Vec<String>,
    /// Include rule: the notes with one of these tags (a nested tag matches its parent, SITE-054).
    pub include_tags: Vec<String>,
    /// Exclude rules, which win over the include rules (SITE-055).
    pub exclude_folders: Vec<String>,
    pub exclude_tags: Vec<String>,
    /// Single notes (vault paths) that are never published, not even with their own `publish: true`
    /// (SITE-091): what the personal-data check's "exclude this note" adds.
    pub exclude_notes: Vec<String>,
    /// The private note types that "all notes" takes in as well, ticked by the person (SITE-056):
    /// `email`, `event`, `post`, `person`.
    pub private_types: Vec<String>,
    /// The publish remote (SITE-064) and its branch; stored, nothing pushes yet.
    pub url: String,
    pub branch: String,
    /// The public address of the built site (SITE-080, SITE-081): with it the site has a
    /// `sitemap.xml` and a `robots.txt`; empty for none.
    pub site_address: String,
    /// Download the images from the web that a published note shows (`![alt](https://…)`) through the cache of #741 and publish them
    /// with the site (EDIT-186, #793); off: they stay links.
    pub web_images: bool,
    /// Publish the files from outside the vault (a library link `@Name/…` or a `file://` link) that a published note shows
    /// (SITE-036, SITE-096); off: they are a placeholder and a warning, and nothing of them leaves this computer.
    pub outside_media: bool,
    #[serde(flatten)]
    pub other: Map<String, Value>,
}

impl PublishSettings {
    pub fn is_default(&self) -> bool {
        *self == PublishSettings::default()
    }
}

/// What an address book holds (ZAM-060): the person's own contact notes, or the contacts of a
/// Zammad organisation (made by the Zammad sync, never by an import).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum BookKind {
    #[default]
    Own,
    Zammad,
    /// The contacts of the CardDAV add-on (#1237, EXT-193): a closed kind the host knows; nothing writes such a book yet.
    Carddav,
}

impl BookKind {
    /// The kind a manifest's `address_book.kind` names (EXT-114): a closed set, the kinds of the sources the host knows; none for another word.
    pub fn of_decl(kind: &str) -> Option<BookKind> {
        match kind {
            "zammad" => Some(BookKind::Zammad),
            "carddav" => Some(BookKind::Carddav),
            _ => None,
        }
    }
}

/// One address book of the vault: a name and the folder of its contact notes (PPL-001, ZAM-060).
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct AddressBook {
    pub name: String,
    pub folder: String,
    pub kind: BookKind,
    /// The property of the notes of an own book that holds the organisation's user ID, compared with the `org-user-id` of a contact of a source
    /// (EXT-115, ZAM-063); empty: the step is skipped. Left out of the file while empty; only a book of kind `own` has one.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub id_property: String,
}

/// What the built-in Zammad kept in the vault's settings (ZAM-044: the computer that syncs and when it last did): read only, to move into
/// `addons.zammad.*` (EXT-103, EXT-108, `addons/migrate_zammad.rs`) when the vault is opened; the add-on keeps these in `vault/state` now.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(default)]
pub struct ZammadVault {
    /// The name of the computer that syncs (`zammad.sync-device`); empty: none was chosen.
    #[serde(rename = "sync-device", skip_serializing_if = "String::is_empty")]
    pub sync_device: String,
    /// When that computer last finished a sync without a failure, seconds since 1970 (`zammad.last-sync`); 0: never.
    #[serde(rename = "last-sync", skip_serializing_if = "is_zero")]
    pub last_sync: i64,
}

fn is_zero(n: &i64) -> bool {
    *n == 0
}

fn is_zero_u32(n: &u32) -> bool {
    *n == 0
}

impl ZammadVault {
    pub fn is_default(&self) -> bool {
        *self == ZammadVault::default()
    }
}

/// The name of the book that the old single people-folder setting is read as.
pub const DEFAULT_BOOK_NAME: &str = "People";

/// `<vault>/.shale/settings.json`
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct VaultSettings {
    pub version: u64,
    /// Folder of the contact notes of the first own address book (for `[[p …` links and people found
    /// when importing). Older versions read only this; it is kept equal to the first own entry of
    /// `address_books` (`sync_people_dir`), and is that entry itself while the list is empty.
    pub people_dir: String,
    /// The address books (PPL-001, ZAM-060): a named list, name and folder each. Empty: the one
    /// book of `people_dir` (`books`). Left out of the file while empty.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub address_books: Vec<AddressBook>,
    /// The bibliography (a `.bib` file of the vault) that a note without its own `bibliography:`
    /// property uses (EDIT-123); empty: none. Left out of the file while it is empty.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub bibliography: String,
    /// The fonts of the exports for a note without its own `print-font`, `print-font-sans` and
    /// `print-font-mono` (CFG-080, ADR-0040 §1): a family name or a vault path; empty: none. Left
    /// out of the file while empty.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub print_font: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub print_font_sans: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub print_font_mono: String,
    /// The days the trash of the vault keeps a date folder before Shale empties it (VAULT-058, CFG-092); 0 turns it
    /// off. Left out of the file while it is the default, 30.
    #[serde(skip_serializing_if = "is_default_trash_days")]
    pub trash_empty_days: u32,
    /// The addons folder (ADDON-001, ADR-0058 §1): the folder below the vault root that holds
    /// everything a source syncs, imports or caches into the vault; `addons` by default. Left out
    /// of the file while it is the default.
    #[serde(skip_serializing_if = "crate::addons::is_default_folder")]
    pub addons_folder: String,
    /// The version of the one-time move of the source folders into the addons folder that ran in this vault (ADDON-027,
    /// ADR-0058 §5.6); 0: it has not. It travels with the vault, so a second device finds the files moved. Left out of
    /// the file while 0.
    #[serde(skip_serializing_if = "is_zero_u32")]
    pub addons_moved: u32,
    /// The add-ons this vault uses (EXT-088, EXT-029): their ids, sorted, no id twice. Written when an add-on is first started for the vault, so
    /// another device of the person offers them and a vault that needs a missing add-on says so. Left out of the file while empty.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub requires: Vec<String>,
    /// What each add-on may write into this vault, by add-on id (EXT-033, EXT-087); left out of the file while empty.
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub addon_grants: std::collections::BTreeMap<String, crate::extension::app::grant::WriteGrant>,
    pub sync: SyncSettings,
    /// The vault's own callout types (EDIT-162): a name, a colour, an icon and aliases each; left
    /// out of the file while the list is empty.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub callout_types: Vec<crate::callout::custom::CustomType>,
    /// The vault's own words for attendee lists beside `attendees` (CFG-097), a list of texts; kept as it is written so that a
    /// hand-edited value neither stops the settings from loading nor is written over. Left out of the file while unset.
    #[serde(skip_serializing_if = "serde_json::Value::is_null")]
    pub attendee_words: serde_json::Value,
    /// The word Shale writes for a new attendee list; unset: `attendees`.
    #[serde(skip_serializing_if = "serde_json::Value::is_null")]
    pub attendee_word: serde_json::Value,
    /// Whether people have colours (PPL-011, ADR-0070): `auto` (the default: own, group and automatic colours), `set` (own and group
    /// colours only) or `off`; left out of the file while it is the default.
    #[serde(skip_serializing_if = "crate::people::colour::Mode::is_default")]
    pub person_colours: crate::people::colour::Mode,
    /// The types Shale declares for property names (EDIT-183): the name in lower case and the word of Obsidian's
    /// `types.json` (`text`, `multitext`, `number`, `checkbox`, `date`, `datetime`). A name that `.obsidian/types.json` types
    /// is not changed. Left out of the file while empty.
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub property_types: std::collections::BTreeMap<String, String>,
    /// What is published as a Hugo site (SITE-052); left out of the file while it is all default.
    #[serde(skip_serializing_if = "PublishSettings::is_default")]
    pub publish: PublishSettings,
    /// The web clipper's preference for this vault (CLIP-071); left out of the file while unset.
    #[serde(skip_serializing_if = "crate::clip::ClipperVault::is_default")]
    pub clipper: crate::clip::ClipperVault,
    /// What the built-in Zammad kept here, read only to move it into `addons.zammad.*` when the vault is opened (EXT-108); left out of the
    /// file once it is moved.
    #[serde(rename = "zammad", skip_serializing_if = "ZammadVault::is_default")]
    pub legacy_zammad: ZammadVault,
    /// The vault's one Paperless-ngx server, its aliases, the completion prefix and what a pick does (DMS-003, DMS-025); never the
    /// token (a keyring secret of the computer, DMS-011). Left out of the file while unset.
    #[serde(skip_serializing_if = "crate::dms::settings::PaperlessVault::is_default")]
    pub paperless: crate::dms::settings::PaperlessVault,
    /// Where Shale saves the files it makes for a note and whether that folder has year and month folders
    /// (VAULT-053, CFG-091); left out of the file while it is the default, `z_media`, dated.
    #[serde(skip_serializing_if = "crate::media::MediaFolder::is_default")]
    pub media: crate::media::MediaFolder,
    /// The note templates of this vault (TPL-040): which folder gets which template; left out of the file while there is no rule.
    #[serde(skip_serializing_if = "TemplatesSettings::is_default")]
    pub templates: TemplatesSettings,
    /// The notes, drawings and missing notes the graph leaves out (LINK-030): the key of each as the graph names it (the path in
    /// the vault with `/` and the extension, or `missing:` and the lower-cased name), sorted, none twice. Left out of the file while
    /// empty. It travels with the vault: it says what the vault's graph is about, so a second device draws the same graph.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub graph_left_out: Vec<String>,
    /// Old key, only read (LINK-047): how the graphs laid their notes out (LINK-031). Each graph view has its own layout now
    /// (`.shale/graphs/<id>.json`, LINK-070); a value found here moves into the first view when the vault opens and the key is not
    /// written again.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub graph_layout: String,
    /// Old key, only read (LINK-047): what the graphs showed (LINK-034 to LINK-036); moves into the first graph view like `graph_layout`.
    #[serde(skip_serializing_if = "GraphFilter::is_default")]
    pub graph_filter: GraphFilter,
    /// Old key, only read (LINK-047): the graph tab followed the note open in any pane (LINK-040); moves into the first graph view.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub graph_follow: bool,
    #[serde(flatten)]
    pub other: Map<String, Value>,
}

/// The templates of a vault (TPL-040). A file written by an older Shale has no `templates` key: it keeps it in `other` and
/// writes it back as it was.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct TemplatesSettings {
    /// A note the person makes in a folder gets the template of its nearest rule (TPL-041).
    pub folder_rules: Vec<FolderRule>,
}

impl TemplatesSettings {
    pub fn is_default(&self) -> bool {
        *self == TemplatesSettings::default()
    }
}

/// One rule of `templates.folder_rules` (TPL-040).
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(default)]
pub struct FolderRule {
    /// The folder, vault-relative with `/`; empty: the top of the vault, so the whole vault.
    pub folder: String,
    /// The id of the template: its path below `templates/notes/` without `.md`, or `<addon-id>/<id>`.
    pub template: String,
}

/// May this folder of the settings (which a synced `.shale/settings.json` can hold) be an address book? A relative
/// folder below the vault with names every system holds (`addons::path::check_addons_name`: no `..`, no drive, no
/// `.git` or `.shale`), and none of the characters a shell reads (`$`, a backtick, `;`, `|`, `&`, `<`, `>`, a quote): the
/// folder is written into the `.gitignore` and into paths (SEC-047).
pub fn safe_book_folder(folder: &str) -> bool {
    !folder.is_empty() && !folder.contains(['$', '`', ';', '|', '&', '<', '>', '"', '\'', '\n', '\r', '\0']) && crate::addons::path::check_addons_name(folder).is_ok()
}

impl VaultSettings {
    /// The address books (PPL-001): the list, or while it is empty the old people-folder setting as
    /// the one book "People".
    pub fn books(&self) -> Vec<AddressBook> {
        if self.address_books.is_empty() {
            vec![AddressBook { name: DEFAULT_BOOK_NAME.into(), folder: self.people_dir.clone(), kind: BookKind::Own, ..Default::default() }]
        } else {
            self.address_books.clone()
        }
    }

    /// The folders of all address books, trimmed of spaces and slashes, without empty ones and
    /// repeats, the people folder (first own book) first. Everything that reads or guards the
    /// contacts (the index, the pickers, mail completion, the publish guard) goes through this.
    pub fn book_folders(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for b in self.books() {
            let f = b.folder.trim().trim_matches('/').to_string();
            if safe_book_folder(&f) && !out.iter().any(|o| o.eq_ignore_ascii_case(&f)) {
                out.push(f);
            }
        }
        out
    }

    /// The folder and the name of each address book, to say which book a note is in (PPL-041).
    pub fn book_names(&self) -> Vec<(String, String)> {
        self.books().into_iter().map(|b| (b.folder, b.name)).collect()
    }

    /// The folder where a new contact note is made: the first own book (a Zammad book is never
    /// written by an import, PPL-003); the old setting when no book is own.
    pub fn new_contact_folder(&self) -> String {
        let trim = |f: &str| f.trim().trim_matches('/').to_string();
        self.books()
            .iter()
            .filter(|b| b.kind == BookKind::Own)
            .map(|b| trim(&b.folder))
            .find(|f| safe_book_folder(f))
            .unwrap_or_else(|| Some(trim(&self.people_dir)).filter(|f| safe_book_folder(f)).unwrap_or_else(|| crate::import::people::DEFAULT_DIR.to_string()))
    }

    /// The book of an address-book family of an add-on (EXT-114, ZAM-060): added after the books the vault has when it has none of this `kind`, with
    /// the family's default `name` and its `folder` (relative to the addons folder; the old people-folder setting is kept as the first book).
    /// False when there was a book of the kind: nothing changes, whatever its name or folder.
    pub fn add_book(&mut self, kind: BookKind, name: &str, folder: &str) -> bool {
        if self.books().iter().any(|b| b.kind == kind) {
            return false;
        }
        let mut list = self.books();
        list.push(AddressBook { name: name.into(), folder: folder.into(), kind, ..Default::default() });
        self.address_books = list;
        self.sync_people_dir();
        true
    }

    /// Make `people_dir` equal to the first own book, so that a Shale that knows no list reads the
    /// same folder. Call after the list was loaded or changed.
    pub fn sync_people_dir(&mut self) {
        if !self.address_books.is_empty() {
            self.people_dir = self.new_contact_folder();
        }
    }
}

fn is_default_trash_days(d: &u32) -> bool {
    *d == crate::trash::DEFAULT_KEEP_DAYS
}

impl Default for VaultSettings {
    fn default() -> Self {
        VaultSettings {
            version: Self::CURRENT,
            people_dir: crate::import::people::DEFAULT_DIR.into(),
            address_books: Vec::new(),
            bibliography: String::new(),
            print_font: String::new(),
            print_font_sans: String::new(),
            print_font_mono: String::new(),
            trash_empty_days: crate::trash::DEFAULT_KEEP_DAYS,
            addons_folder: crate::addons::DEFAULT_FOLDER.into(),
            addons_moved: 0,
            requires: Vec::new(),
            addon_grants: Default::default(),
            sync: SyncSettings::default(),
            callout_types: Vec::new(),
            attendee_words: serde_json::Value::Null,
            attendee_word: serde_json::Value::Null,
            person_colours: Default::default(),
            property_types: Default::default(),
            publish: PublishSettings::default(),
            clipper: Default::default(),
            legacy_zammad: ZammadVault::default(),
            paperless: Default::default(),
            media: crate::media::MediaFolder::default(),
            templates: TemplatesSettings::default(),
            graph_left_out: Vec::new(),
            graph_layout: String::new(),
            graph_filter: GraphFilter::default(),
            graph_follow: false,
            other: Map::new(),
        }
    }
}

impl Versioned for VaultSettings {
    const CURRENT: u64 = 1;
    const WHAT: &'static str = "vault settings";
    fn step(_json: &mut Map<String, Value>, from: u64) {
        match from {
            // 0 → 1: the first versioned format; the fields are unchanged.
            0 => {}
            _ => unreachable!("no migration from version {from}"),
        }
    }
}

/// `<vault>/.shale/state.json`
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct VaultState {
    pub version: u64,
    /// The tabs open when the app was closed, in tab order, each with its pin (NAV-026). With
    /// split panes (NAV-032) these are the tabs of the first pane (what a Shale without panes reads).
    pub tabs: Vec<SavedTab>,
    /// The panes side by side, left to right, each with its tabs (NAV-026, NAV-032); empty in a
    /// file from before panes, which loads as one pane made of `tabs`.
    pub panes: Vec<SavedPane>,
    /// The index of the pane that had the focus.
    pub focused_pane: usize,
    /// The free subfolder used for the last import of mails and events, **relative to the mail source
    /// folder** (`addons/Mail`, IMP-006, ADDON-013); empty: none. An older Shale kept a vault folder here.
    pub last_import_folder: String,
    /// The free subfolder used for the last saved post, relative to the social source folder
    /// (`addons/Social`, SOC-012); empty: none.
    pub last_social_folder: String,
    /// The folder used for the last import of the person's own files and notes (vault-relative).
    pub last_own_folder: String,
    /// Tags used for imports, most recent first.
    pub recent_tags: Vec<String>,
    /// What the note export dialog had last: the engine and the LaTeX set and kind (TEX-016).
    pub latex_export: LatexExport,
    /// The folded blocks of the notes (vault-relative path), kept across restarts (EDIT-079); an
    /// entry that cannot be read is dropped, and an empty list is a note whose folds were all
    /// opened (so that its start folds do not come back).
    #[serde(deserialize_with = "folds_lenient", skip_serializing_if = "BTreeMap::is_empty")]
    pub folds: BTreeMap<String, Vec<crate::fold::Key>>,
    /// The branches of an add-on's tree view (EXT-122) that differ from the default, by the key of the view (`zammad/ticket`): what is
    /// folded and what is open. A damaged or oversized entry is dropped when the state is read.
    #[serde(deserialize_with = "tree_folds_lenient", skip_serializing_if = "BTreeMap::is_empty")]
    pub tree_folds: BTreeMap<String, Vec<String>>,
    /// The chips of the filters of an add-on's tree view (EXT-124), by the key of the view: one text per chip. A damaged or oversized entry is
    /// dropped when the state is read; they can name people, so they are here and not in `settings.json`.
    #[serde(deserialize_with = "tree_filters_lenient", skip_serializing_if = "BTreeMap::is_empty")]
    pub tree_filters: BTreeMap<String, Vec<String>>,
    /// The current colour of the toolbar's highlight and font colour buttons as `#RRGGBB`
    /// (EDIT-054, NAV-040); absent or unreadable: the default.
    #[serde(skip_serializing_if = "Option::is_none", deserialize_with = "text_or_none")]
    pub highlight_colour: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none", deserialize_with = "text_or_none")]
    pub font_colour: Option<String>,
    /// The text files whose line ends the person chose to keep when the tab asked to convert them (EDIT-315), vault-relative paths.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub keep_line_ends: Vec<String>,
    /// The text files whose encoding the person chose to keep when the tab asked to convert them to UTF-8 (EDIT-315, ADR-0079).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub keep_encoding: Vec<String>,
    /// The character set the person chose for a text file in the menu of its status line (EDIT-315), by vault-relative path, by name
    /// (`ISO-8859-2`): it wins over the detector. A file without an entry is detected.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub text_charsets: BTreeMap<String, String>,
    #[serde(flatten)]
    pub other: Map<String, Value>,
}

/// A text, or none for a value of another kind (a hand-edited colour must not make the state unreadable).
fn text_or_none<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
    Ok(match Value::deserialize(d)? {
        Value::String(s) => Some(s),
        _ => None,
    })
}

/// The saved folds; a note whose entry is not a list of folds loses its folds, the state stays readable.
fn folds_lenient<'de, D: serde::Deserializer<'de>>(d: D) -> Result<BTreeMap<String, Vec<crate::fold::Key>>, D::Error> {
    Ok(match Value::deserialize(d)? {
        Value::Object(m) => m.into_iter().filter_map(|(k, v)| serde_json::from_value(v).ok().map(|keys| (k, keys))).collect(),
        _ => BTreeMap::new(),
    })
}

/// The bounds of the saved state of the tree views of the add-ons (EXT-122, EXT-124). The state is read here, so the numbers live here and
/// the views (`addon_ui`) take them from here.
pub const TREE_MAX_KEY: usize = 512;
/// The most views whose folds, and whose chips, are kept.
pub const TREE_MAX_VIEWS: usize = 32;
/// The most folds kept for a view.
pub const TREE_MAX_FOLDS: usize = 2000;
/// The longest saved chip, in characters: more than the longest chip that can be made.
pub const TREE_MAX_ENTRY: usize = 2048;
/// The most chips kept for a view.
pub const TREE_MAX_CHIPS: usize = 64;

/// A saved map of views to lists of texts, read leniently: an entry that is no list loses its non-text parts, a view with a name that is too
/// long is dropped, an entry of more than `entry_len` characters is dropped, and the lists (`list_len`) and the number of views are bounded;
/// the state stays readable.
pub fn bounded_lists(value: Value, entry_len: usize, list_len: usize) -> BTreeMap<String, Vec<String>> {
    match value {
        Value::Object(m) => m
            .into_iter()
            .filter(|(k, _)| k.chars().count() <= TREE_MAX_KEY)
            .filter_map(|(k, v)| match v {
                Value::Array(a) => Some((k, a.into_iter().filter_map(|x| x.as_str().map(str::to_string)).filter(|s| s.chars().count() <= entry_len).take(list_len).collect())),
                _ => None,
            })
            .take(TREE_MAX_VIEWS)
            .collect(),
        _ => BTreeMap::new(),
    }
}

/// The saved folds of the tree views (EXT-122), read leniently ([`bounded_lists`]).
fn tree_folds_lenient<'de, D: serde::Deserializer<'de>>(d: D) -> Result<BTreeMap<String, Vec<String>>, D::Error> {
    Ok(bounded_lists(Value::deserialize(d)?, TREE_MAX_KEY + 1, TREE_MAX_FOLDS))
}

/// The saved chips of the tree views (EXT-124), read leniently ([`bounded_lists`]).
fn tree_filters_lenient<'de, D: serde::Deserializer<'de>>(d: D) -> Result<BTreeMap<String, Vec<String>>, D::Error> {
    Ok(bounded_lists(Value::deserialize(d)?, TREE_MAX_ENTRY, TREE_MAX_CHIPS))
}

/// The colour the highlight button starts with: neon yellow (EDIT-054).
pub const DEFAULT_HIGHLIGHT: [u8; 3] = [255, 255, 0];
/// The colour the font colour button starts with: red (EDIT-054).
pub const DEFAULT_FONT: [u8; 3] = [229, 62, 62];

impl VaultState {
    /// The colours of the highlight and the font colour button: the saved ones, a default for a
    /// value that is missing or not a `#RRGGBB` colour (NAV-040).
    pub fn toolbar_colours(&self) -> [[u8; 3]; 2] {
        let read = |v: &Option<String>, default: [u8; 3]| match v.as_deref().and_then(crate::colour_tags::parse_hex) {
            Some([r, g, b, 255]) => [r, g, b],
            _ => default,
        };
        [read(&self.highlight_colour, DEFAULT_HIGHLIGHT), read(&self.font_colour, DEFAULT_FONT)]
    }

    /// Remember the colours of the two buttons (written as `#RRGGBB`); nothing changes when they are
    /// what is saved already.
    pub fn set_toolbar_colours(&mut self, colours: [[u8; 3]; 2]) {
        if colours == self.toolbar_colours() {
            return;
        }
        self.highlight_colour = Some(crate::colour_tags::hex(colours[0]));
        self.font_colour = Some(crate::colour_tags::hex(colours[1]));
    }
}

/// The last choices of the note export dialog in this vault.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct LatexExport {
    /// The export went through LaTeX (else the built-in export).
    pub latex: bool,
    /// The template set (its folder name) and the kind (its id).
    pub set: String,
    pub kind: String,
    /// The guided setup of the LaTeX export has been opened in this vault (finished or cancelled):
    /// it does not open by itself again (TEX-017).
    pub setup_seen: bool,
}

impl Default for VaultState {
    fn default() -> Self {
        VaultState {
            version: Self::CURRENT,
            tabs: vec![],
            panes: vec![],
            focused_pane: 0,
            last_import_folder: String::new(),
            last_social_folder: String::new(),
            last_own_folder: String::new(),
            recent_tags: vec![],
            latex_export: LatexExport::default(),
            folds: BTreeMap::new(),
            tree_folds: BTreeMap::new(),
            tree_filters: BTreeMap::new(),
            highlight_colour: None,
            font_colour: None,
            keep_line_ends: vec![],
            keep_encoding: vec![],
            text_charsets: BTreeMap::new(),
            other: Map::new(),
        }
    }
}

/// One saved pane: its tabs, the open one (an index into `tabs`) and its width weight.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct SavedPane {
    pub tabs: Vec<SavedTab>,
    pub active: usize,
    pub weight: f32,
    #[serde(flatten)]
    pub other: Map<String, Value>,
}

impl Default for SavedPane {
    fn default() -> Self {
        SavedPane { tabs: vec![], active: 0, weight: 1.0, other: Map::new() }
    }
}

/// One saved tab: a note or drawing (`file`, vault-relative, '/' separated) or a Feeds tab
/// (`feed`), and whether it is pinned. A note tab also has where the cursor was, how far the view
/// was scrolled and whether it was in the reading view (NAV-038, NAV-039).
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct SavedTab {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub feed: Option<crate::social::FeedRef>,
    /// The room of a chat tab (CHAT-109).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub chat: Option<crate::chat::ChatRef>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub pinned: bool,
    /// The selection of the note as two char indices (`[primary, secondary]`, the moving end
    /// first; equal ones are a cursor), counted in characters of the text, so they are always on a
    /// character boundary. Absent: no cursor was placed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cursor: Option<[usize; 2]>,
    /// The scroll offset of the note view in points, rounded down to whole points.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scroll: Option<u32>,
    /// The note was shown in the reading view.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub reading: bool,
    /// The kind of a tab that is neither a note, a drawing nor a Feeds tab (NAV-044): one of
    /// [`SavedTab::MAIL`], [`SavedTab::CALENDAR`], [`SavedTab::TASKS`], [`SavedTab::GRAPH`], [`SavedTab::BOARDS`],
    /// [`SavedTab::SETTINGS_FILE`], or the key of a source's view (EXT-046). A value this version does not know
    /// is not brought back, and it is kept as it is and saved again (the source may be an extension that is not installed).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub view: Option<String>,
    /// Where the mail view was left (NAV-045), on a `mail` tab.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mail: Option<SavedMail>,
    /// Where the calendar was left (NAV-046), on a `calendar` tab.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub calendar: Option<SavedCalendar>,
    /// The filter of the Tasks view when it is not the default (NAV-047), on a `tasks` tab.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tasks: Option<SavedTasks>,
    /// The switches of the graph when they are not the default (NAV-047), on a `graph` tab.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub graph: Option<SavedGraph>,
    /// The switch and the sort of the Unlinked notes view when they are not the default (NAV-074), on an `unlinked` tab.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unlinked: Option<SavedUnlinked>,
    /// The board the boards view showed (BOARD-007, vault-relative, '/' separated), on a `boards` tab.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub board: Option<String>,
    #[serde(flatten)]
    pub other: Map<String, Value>,
}

impl SavedTab {
    pub const MAIL: &'static str = "mail";
    pub const CALENDAR: &'static str = "calendar";
    pub const TASKS: &'static str = "tasks";
    pub const GRAPH: &'static str = "graph";
    pub const BOARDS: &'static str = "boards";
    pub const KEYMAP: &'static str = "keymap";
    pub const UNLINKED: &'static str = "unlinked";
    pub const TRASH: &'static str = "trash";
    pub const SETTINGS_FILE: &'static str = "settings_file";

    /// A tab of the main view of a source, stored by the registry key of the source (EXT-046): the
    /// bare name for a built-in source (`"mail"`, as before the registry), the whole key for another.
    pub fn of_source(key: &crate::registry::Key) -> SavedTab {
        SavedTab { view: Some(crate::sidebar_sources::stored_id(key).into()), ..SavedTab::default() }
    }

    /// The registry key of the view of this tab (a bare name is a built-in one), or None for a tab
    /// that is a note or a Feeds or Chat tab, or whose `view` is no key at all.
    pub fn view_key(&self) -> Option<crate::registry::Key> {
        let view = self.view.as_deref()?;
        if view.contains('/') {
            crate::registry::Key::parse(view).ok()
        } else {
            crate::registry::Key::core(view).ok()
        }
    }
}

/// The place of the mail view: the folder of an account and the open message (NAV-045).
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct SavedMail {
    /// The account id.
    pub account: String,
    /// The folder as the server spells it (what the index stores, not the row id, which a rebuilt
    /// index numbers again).
    pub folder: String,
    /// The UID of the open message, when one was open.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub uid: Option<u32>,
    #[serde(flatten)]
    pub other: Map<String, Value>,
}

/// The place of the calendar: the mode (`month`, `week` or `day`) and the shown day (NAV-046).
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct SavedCalendar {
    pub mode: String,
    /// The shown day as a number of days since 1970-01-01 (the local day number of the calendar).
    pub day: i64,
    #[serde(flatten)]
    pub other: Map<String, Value>,
}

/// The filter of the Tasks view (NAV-047).
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct SavedTasks {
    pub query: String,
    pub show_done: bool,
    pub only_due: bool,
    #[serde(flatten)]
    pub other: Map<String, Value>,
}

/// The switch and the sort of the Unlinked notes view (NAV-074): the names of `unlinked::Mode` and
/// `unlinked::Sort`, each empty while it is the default.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct SavedUnlinked {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub mode: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub sort: String,
    #[serde(flatten)]
    pub other: Map<String, Value>,
}

/// What the graphs of a vault show (LINK-034 to LINK-036), the vault's choice: the years, months and note types that are switched off (so a year
/// or type that appears later is on), whether the notes without a date show, how many of the most linked notes the filter lists, and the limit
/// on the links of a busy note in the year rings, and the one month of one year the graph is focused on (LINK-039).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct GraphFilter {
    /// the years that are off, sorted
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub years_off: Vec<i32>,
    /// the months that are off, 1 to 12, sorted
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub months_off: Vec<u32>,
    #[serde(skip_serializing_if = "is_off")]
    pub undated_off: bool,
    /// the note types that are off, by id (LINK-049); a type that appears later is on; sorted
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub types_off: Vec<String>,
    /// how many of the most linked notes the filter lists
    pub top: usize,
    /// in the year rings a note with more than `limit_over` links draws only its `limit_keep` newest
    pub limit_links: bool,
    pub limit_over: usize,
    pub limit_keep: usize,
    /// only the notes of this month of this year (year, month 1 to 12): a click on a month part of a ring (LINK-039)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub focus: Option<(i32, u32)>,
    /// whether the graph shows a node for each tag, linked to its notes (LINK-058); off by default
    #[serde(skip_serializing_if = "is_off")]
    pub tags: bool,
    /// which tags show while `tags` is on (LINK-058)
    #[serde(skip_serializing_if = "TagScope::is_all")]
    pub tag_scope: TagScope,
}

fn is_off(on: &bool) -> bool {
    !*on
}

/// Which tag nodes a graph shows (LINK-058): all those of the notes in it, or only those near the open note (the open note of a local graph or of
/// a graph with a focus; a graph without one shows all of them).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum TagScope {
    #[default]
    All,
    /// only the tags of the open note
    Open,
    /// only the tags of the open note and of the notes it links to
    OpenLinked,
}

impl TagScope {
    fn is_all(&self) -> bool {
        *self == TagScope::All
    }
}

impl GraphFilter {
    pub const TOP: std::ops::RangeInclusive<usize> = 1..=50;
    pub const OVER: std::ops::RangeInclusive<usize> = 1..=1000;
    pub const KEEP: std::ops::RangeInclusive<usize> = 1..=100;

    /// The filter with every number inside its range and the lists sorted, once each, with years and months that exist.
    pub fn clamped(mut self) -> GraphFilter {
        self.top = self.top.clamp(*Self::TOP.start(), *Self::TOP.end());
        self.limit_over = self.limit_over.clamp(*Self::OVER.start(), *Self::OVER.end());
        self.limit_keep = self.limit_keep.clamp(*Self::KEEP.start(), *Self::KEEP.end());
        self.years_off.sort_unstable();
        self.years_off.dedup();
        self.months_off.retain(|m| (1..=12).contains(m));
        self.months_off.sort_unstable();
        self.months_off.dedup();
        self.types_off.retain(|t| !t.is_empty() && t.len() <= 200 && t != crate::note_types::MISSING);
        self.types_off.sort_unstable();
        self.types_off.dedup();
        self.types_off.truncate(200);
        self.focus = self.focus.filter(|(_, m)| (1..=12).contains(m));
        self
    }

    pub fn is_default(&self) -> bool {
        *self == GraphFilter::default()
    }

    /// Whether a note made on the day number `day` (none: without a date) is shown.
    pub fn shows(&self, day: Option<i64>) -> bool {
        match day {
            None => !self.undated_off && self.focus.is_none(),
            Some(d) => {
                let (y, m, _) = crate::time::civil_from_days(d);
                self.focus.is_none_or(|f| f == (y, m)) && !self.years_off.contains(&y) && !self.months_off.contains(&m)
            }
        }
    }

    /// Whether a note of the type `id` is shown (LINK-049). A missing note has its own switch, **Show missing notes**, so it is never hidden here.
    pub fn shows_type(&self, id: &str) -> bool {
        id == crate::note_types::MISSING || !self.types_off.iter().any(|t| t == id)
    }

    /// Whether no year, month or kind of note is switched off and no month is focused on.
    pub fn shows_all(&self) -> bool {
        self.years_off.is_empty() && self.months_off.is_empty() && !self.undated_off && self.types_off.is_empty() && self.focus.is_none()
    }
}

impl Default for GraphFilter {
    fn default() -> Self {
        GraphFilter { years_off: vec![], months_off: vec![], undated_off: false, types_off: vec![], top: 10, limit_links: true, limit_over: 20, limit_keep: 10, focus: None, tags: false, tag_scope: TagScope::All }
    }
}

/// The switches of the graph of the whole vault (NAV-047): what it hides.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct SavedGraph {
    pub hide_missing: bool,
    pub hide_orphans: bool,
    /// every note instead of the 500 most linked (LINK-029)
    pub show_all: bool,
    /// the graph view the tab shows (LINK-070): left out for `main`, the graph tab of the ribbon
    #[serde(skip_serializing_if = "String::is_empty")]
    pub id: String,
    #[serde(flatten)]
    pub other: Map<String, Value>,
}

impl Versioned for VaultState {
    const CURRENT: u64 = 2;
    const WHAT: &'static str = "vault session state";
    fn step(json: &mut Map<String, Value>, from: u64) {
        match from {
            // 0 → 1: the first versioned format; the fields are unchanged.
            0 => {}
            // 1 → 2 (NAV-026): `open_files`, `pinned_files` and `open_feeds` become one ordered
            // list `tabs`: the notes in their order (pinned ones first), then the Feeds tabs.
            1 => {
                let take = |json: &mut Map<String, Value>, k: &str| match json.remove(k) {
                    Some(Value::Array(a)) => a,
                    _ => vec![],
                };
                let files = take(json, "open_files");
                let pinned = take(json, "pinned_files");
                let feeds = take(json, "open_feeds");
                let mut tabs: Vec<(bool, Value)> = vec![];
                for f in files.into_iter().filter(|f| f.is_string()) {
                    let pin = pinned.contains(&f);
                    tabs.push((pin, serde_json::json!({"file": f, "pinned": pin})));
                }
                tabs.extend(feeds.into_iter().map(|f| (false, serde_json::json!({"feed": f}))));
                tabs.sort_by_key(|(pin, _)| !pin);
                json.insert("tabs".into(), Value::Array(tabs.into_iter().map(|(_, t)| t).collect()));
            }
            _ => unreachable!("no migration from version {from}"),
        }
    }
}

/// `<vault>/.shale/undo/<hash>.json`: the undo history of one note (EDIT-022).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct UndoFile {
    pub version: u64,
    /// The note, vault-relative, '/' separated.
    pub path: String,
    pub undo: Vec<crate::undo::Edit>,
    pub redo: Vec<crate::undo::Edit>,
    /// The note text after the last step.
    pub known: Option<String>,
    /// The file of the note may hold a version Shale did not write that is not kept yet (DATA-047). `None`: a file of an older Shale, which
    /// does not say.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub outside: Option<bool>,
    #[serde(flatten)]
    pub other: Map<String, Value>,
}

impl Default for UndoFile {
    fn default() -> Self {
        UndoFile { version: Self::CURRENT, path: String::new(), undo: vec![], redo: vec![], known: None, outside: None, other: Map::new() }
    }
}

impl Versioned for UndoFile {
    const CURRENT: u64 = 1;
    const WHAT: &'static str = "undo history";
    fn step(_json: &mut Map<String, Value>, from: u64) {
        match from {
            // 0 → 1: the first versioned format; the fields are unchanged.
            0 => {}
            _ => unreachable!("no migration from version {from}"),
        }
    }
}

/// Per-vault fields that older versions kept in the global config (moved by CFG-008).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct LegacyVaultFields {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub people_dir: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub open_files: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_import_folder: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recent_tags: Option<Vec<String>>,
}

impl LegacyVaultFields {
    pub fn is_empty(&self) -> bool {
        *self == LegacyVaultFields::default()
    }
}

pub const SETTINGS_FILE: &str = "settings.json";
pub const STATE_FILE: &str = "state.json";

mod split_state;
#[cfg(test)]
pub use split_state::NothingPrivate;
use split_state::{merge, split, DeviceState};
pub use split_state::{Privacy, PRIVATE_STATE_FILE};

fn state_error(e: std::io::Error) -> String {
    format!("Could not save the vault state: {e}")
}

/// The session state from `state.json` and the file of this device (SYNC-234): what this device had when `state.json` is what it
/// wrote (or was not replaced since, or cannot be used), else the two together.
fn joined_state(shared: Loaded<VaultState>, device: Loaded<DeviceState>) -> VaultState {
    // (a damaged file of this device was set aside: it reads as not there, and was told)
    if !device.existed || (device.problem.is_some() && device.writable) {
        return shared.value;
    }
    let d = device.value;
    // (a `state.json` that was damaged and could not be moved aside reads as the defaults)
    let unchanged = !shared.existed || (shared.problem.is_some() && shared.value == VaultState::default()) || shared.value == d.written || shared.bytes.as_deref().map(crate::digest::sha256_hex).as_deref() == Some(d.before.as_str());
    if unchanged {
        d.full
    } else {
        merge(&d.full, &d.written, &shared.value)
    }
}

/// A vault's settings and session state, loaded from and saved to its `.shale/` folder.
#[derive(Debug, Default)]
pub struct VaultData {
    /// The vault folder; empty = no vault (nothing is saved).
    pub root: PathBuf,
    pub settings: VaultSettings,
    pub state: VaultState,
    settings_writable: bool,
    state_writable: bool,
    settings_existed: bool,
    state_existed: bool,
    /// The settings file as it was when it was loaded or last written (None: there was none): a save looks at the file
    /// first, and when it is not this any more, another program or a sync changed it meanwhile (CFG-094).
    settings_stamp: Option<Vec<u8>>,
    /// The settings as they were then, as JSON: what a save compares each key with to know which ones were changed here.
    settings_base: Value,
    /// What the person was told about the settings file the last time a save could not go through, so the same
    /// thing is not said every 5 seconds.
    settings_told: Option<String>,
    /// Said to the person after a save that kept a copy of the other version of a key (CFG-094); the window shows and clears it.
    pub notices: Vec<String>,
    /// The vault's tree lock (SYNC-013), set by the window: every save of the settings holds it, so a merge by the sync is not written over in between.
    pub tree: TreeHandle,
    /// The file that keeps settings changed at an earlier exit, taken over by [`take_rescued`](VaultData::take_rescued): removed when they are saved.
    rescued: Option<PathBuf>,
    /// The repository of the vault was told to ignore the file of this device (SYNC-235): once is enough while the vault is open.
    excluded: bool,
}

/// The vault's [`TreeLock`](crate::git::TreeLock) in a [`VaultData`] (which is `Debug`, the lock is not).
#[derive(Clone, Default)]
pub struct TreeHandle(pub Option<crate::git::TreeLock>);

impl std::fmt::Debug for TreeHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(if self.0.is_some() { "TreeHandle(set)" } else { "TreeHandle(none)" })
    }
}

/// What a save of the settings did.
#[derive(Debug, PartialEq, Eq)]
pub enum SettingsSave {
    /// Nothing was changed here, or the file already holds the settings.
    Unchanged,
    /// The file was written.
    Written,
    /// The vault was busy (the tree lock is held by a sync): the change stays and the save is tried again.
    Busy,
}

/// The one lock of the read-change-write of a vault's settings file, shared by the window and the threads that change the file
/// (`vault/state` of an add-on, CFG-094): whoever loads, changes and saves it holds it throughout, so neither loses the other's change.
pub type SettingsGate = std::sync::MutexGuard<'static, ()>;

static SETTINGS_GATE: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Wait for [`SettingsGate`].
pub fn settings_gate() -> SettingsGate {
    SETTINGS_GATE.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

impl VaultData {
    pub fn settings_path(root: &Path) -> PathBuf {
        root.join(".shale").join(SETTINGS_FILE)
    }

    pub fn state_path(root: &Path) -> PathBuf {
        crate::device_local::local_dir(root).join(STATE_FILE)
    }

    /// The file of this device beside `state.json` (SYNC-230).
    pub fn private_state_path(root: &Path) -> PathBuf {
        crate::device_local::local_dir(root).join(PRIVATE_STATE_FILE)
    }

    /// Load the files of the vault at `root`; problems are returned for the user.
    pub fn load(root: &Path) -> (VaultData, Vec<String>) {
        let s = load::<VaultSettings>(&Self::settings_path(root));
        let t = load::<VaultState>(&Self::state_path(root));
        let d = load::<DeviceState>(&Self::private_state_path(root));
        let problems = s.problem.iter().chain(t.problem.iter()).chain(d.problem.iter()).cloned().collect();
        let state_existed = t.existed || d.existed;
        let state_writable = t.writable;
        let state = joined_state(t, d);
        let mut settings = s.value;
        settings.sync_people_dir();
        let settings_base = serde_json::to_value(&settings).unwrap_or(Value::Null);
        let d = VaultData {
            root: root.to_path_buf(),
            settings,
            state,
            settings_writable: s.writable,
            state_writable,
            settings_existed: s.existed,
            state_existed,
            settings_stamp: s.bytes,
            settings_base,
            settings_told: None,
            notices: Vec::new(),
            tree: TreeHandle::default(),
            rescued: None,
            excluded: false,
        };
        (d, problems)
    }

    /// Read the settings again (after git sync brought a new version).
    pub fn reload_settings(&mut self) -> Option<String> {
        if self.root.as_os_str().is_empty() {
            return None;
        }
        let s = load::<VaultSettings>(&Self::settings_path(&self.root));
        self.settings = s.value;
        self.settings.sync_people_dir();
        self.settings_writable = s.writable;
        self.settings_existed = s.existed;
        self.settings_stamp = s.bytes;
        self.settings_base = serde_json::to_value(&self.settings).unwrap_or(Value::Null);
        s.problem
    }

    /// Whether a setting was changed here since the file was loaded or written: only then a save writes the settings
    /// file. Settings that were not changed here are never written back, so an older copy in memory cannot undo what
    /// a sync or another program put into the file (CFG-094).
    pub fn settings_dirty(&self) -> bool {
        self.settings_writable && !self.root.as_os_str().is_empty() && serde_json::to_value(&self.settings).ok().as_ref() != Some(&self.settings_base)
    }

    /// Does the settings file hold the settings as they are in memory (#1549)? A vault is open, its settings may be written, and none was changed here that is not in the file:
    /// `settings_base` moves only when the file was written or read (`write_settings`, a take-over of the file's version, a load), so a save that failed, one that waited for the
    /// tree lock and settings of a newer Shale all leave this false or the settings dirty. Settings that are all the defaults and a file that was never made are the same thing:
    /// removing the only setting writes the defaults (the file is then there), and what was never saved needs no file. What waits for the settings to be in the file (the token
    /// of a removed Paperless server) goes only when this says yes.
    pub fn settings_in_file(&self) -> bool {
        self.settings_writable && !self.root.as_os_str().is_empty() && !self.settings_dirty()
    }

    /// Both files may be written.
    pub fn writable(&self) -> bool {
        self.settings_writable && self.state_writable
    }

    /// Whether the settings may be changed (false for a file from a newer Shale).
    pub fn settings_writable(&self) -> bool {
        self.settings_writable
    }

    /// Take over the per-vault fields of an old global config, but only into files this vault
    /// did not have yet (CFG-008). Returns whether anything was taken over.
    pub fn adopt_legacy(&mut self, old: &LegacyVaultFields) -> bool {
        let mut any = false;
        if !self.settings_existed && self.settings_writable {
            if let Some(p) = &old.people_dir {
                self.settings.people_dir = p.clone();
                any = true;
            }
        }
        if !self.state_existed && self.state_writable {
            if let Some(f) = &old.open_files {
                self.state.tabs = f.iter().map(|f| SavedTab { file: Some(f.clone()), ..SavedTab::default() }).collect();
                any = true;
            }
            if let Some(f) = &old.last_import_folder {
                self.state.last_import_folder = f.clone();
                any = true;
            }
            if let Some(t) = &old.recent_tags {
                self.state.recent_tags = t.clone();
                any = true;
            }
        }
        any
    }

    /// Write both files (atomically, only when changed). Files that may not be written are
    /// skipped silently; their problem was reported when they were loaded.
    pub fn save(&mut self) -> Result<(), String> {
        if self.root.as_os_str().is_empty() {
            return Ok(());
        }
        let mut errors = vec![];
        if let Err(e) = self.save_settings() {
            errors.push(e);
        }
        if let Err(e) = self.save_state() {
            errors.push(e);
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors.join("; "))
        }
    }

    /// `.shale/` or a file in it that is a link would send the write out of the vault (SEC-047); the state file is in
    /// the device-local folder, which is outside the vault when it is synced.
    fn checked(&self, p: PathBuf) -> std::io::Result<PathBuf> {
        if p.starts_with(&self.root) {
            crate::vault::write_path(&self.root, &p)
        } else {
            Ok(p)
        }
    }

    /// Keep the session state where no check can be made of what is private (no vault is open, or the caller has none): `state.json`
    /// is not touched, and what differs from it is kept in the file of this device (SYNC-232).
    pub fn save_state(&mut self) -> Result<(), String> {
        if self.root.as_os_str().is_empty() || !self.state_writable {
            return Ok(());
        }
        self.keep_state_here().map_err(state_error)
    }

    fn keep_state_here(&mut self) -> std::io::Result<()> {
        let shared = load::<VaultState>(&self.checked(Self::state_path(&self.root))?);
        let path = self.checked(Self::private_state_path(&self.root))?;
        let device = load::<DeviceState>(&path);
        let unchanged = if device.existed { device.value.full == self.state } else { shared.value == self.state };
        if unchanged {
            return Ok(());
        }
        let before = shared.bytes.as_deref().map(crate::digest::sha256_hex).unwrap_or_default();
        let next = DeviceState { version: DeviceState::CURRENT, full: self.state.clone(), written: shared.value, before, held: device.value.held };
        self.state_existed |= self.save_device(&path, &next, device.writable)?;
        Ok(())
    }

    /// Write the file of this device. Git is told to ignore it first (SYNC-235); a repository that comes later is found at a later
    /// write, or when a sync starts.
    fn save_device(&mut self, path: &Path, next: &DeviceState, writable: bool) -> std::io::Result<bool> {
        if !self.excluded && Self::private_state_path(&self.root).starts_with(&self.root) {
            self.excluded = crate::git::exclude::private_state(&self.root);
        }
        save(path, next, writable)
    }

    /// Write the session state (the open files and the cursor change all the time, NAV-041); the settings file is not touched. What
    /// `privacy` says is private goes to the file of this device only (SYNC-230). That file is written first: a cut between the two
    /// writes loses nothing (SYNC-233).
    pub fn save_state_checked(&mut self, privacy: &dyn Privacy) -> Result<(), String> {
        if self.root.as_os_str().is_empty() || !self.state_writable {
            return Ok(());
        }
        self.write_split(Some(privacy)).map_err(state_error)
    }

    /// Write the whole session state to `state.json`: the person said the server of the sync is theirs (SYNC-241). Returns
    /// without writing under the same conditions as [`save_state_checked`](Self::save_state_checked).
    pub fn save_state_whole(&mut self) -> Result<(), String> {
        if self.root.as_os_str().is_empty() || !self.state_writable {
            return Ok(());
        }
        self.write_split(None).map_err(state_error)
    }

    /// Can `state.json` be written at all (a file of a newer Shale cannot)?
    pub fn state_can_be_written(&self) -> bool {
        self.state_writable
    }

    /// `None`: nothing is left out; the record of what was kept back stays, for when the check runs again (SYNC-239).
    fn write_split(&mut self, privacy: Option<&dyn Privacy>) -> std::io::Result<()> {
        let state_path = self.checked(Self::state_path(&self.root))?;
        let path = self.checked(Self::private_state_path(&self.root))?;
        let device = load::<DeviceState>(&path);
        let (shared, held) = match privacy {
            Some(p) => split(&self.state, p, &device.value.held),
            None => (self.state.clone(), device.value.held.clone()),
        };
        let private = shared != self.state;
        if private || device.existed {
            let on_disk = crate::fsutil::read(&state_path).ok();
            let same = device.existed && device.value.full == self.state && device.value.written == shared && device.value.held == held && on_disk.as_deref() == Some(to_bytes(&shared).as_slice());
            if !same {
                if !device.writable && private {
                    return Err(std::io::Error::other(format!("{} cannot be written, so the synced state is left as it is", path.display())));
                }
                let before = on_disk.as_deref().map(crate::digest::sha256_hex).unwrap_or_default();
                let next = DeviceState { version: DeviceState::CURRENT, full: self.state.clone(), written: shared.clone(), before, held };
                self.save_device(&path, &next, device.writable)?;
            }
        }
        self.state_existed |= save(&state_path, &shared, self.state_writable)?;
        Ok(())
    }

    /// The lock of the vault's files: the window's, or else the one of this vault in this process (SYNC-160).
    fn tree_lock(&self) -> crate::git::TreeLock {
        self.tree.0.clone().unwrap_or_else(|| crate::git::TreeLock::for_vault(&self.root))
    }

    /// Write the settings (CFG-094). Holds the vault's tree lock when the window set it (waiting a moment for a sync that holds it; when it is still
    /// held, the change stays in memory, an error says so and the window's tick writes it as soon as the lock is free), then the [`SettingsGate`].
    /// A caller that holds the tree lock itself must use [`save_settings_with`](Self::save_settings_with) or leave the save to the tick: the lock is not re-entrant.
    pub fn save_settings(&mut self) -> Result<(), String> {
        if self.root.as_os_str().is_empty() {
            return Ok(());
        }
        let lock = self.tree_lock();
        let tree = if self.settings_dirty() || !self.settings_existed {
            lock.hold_for(std::time::Duration::from_millis(200)).ok_or("The vault settings are kept and are saved when the sync has finished.")?
        } else {
            // nothing of ours to write: what another program saved is taken over when the files are free, and otherwise at a later save
            let Some(tree) = lock.try_hold() else { return Ok(()) };
            tree
        };
        let gate = settings_gate();
        self.save_settings_with(&gate, &tree).map(|_| ())
    }

    /// [`save_settings`](Self::save_settings) for the window's tick: it does nothing while no setting was changed here, and while a
    /// sync holds the vault's tree lock (`tree`) it leaves the change in memory and says [`SettingsSave::Busy`], to be tried again.
    pub fn save_settings_unless_busy(&mut self, tree: &crate::git::TreeLock) -> Result<SettingsSave, String> {
        if !self.settings_dirty() {
            return Ok(SettingsSave::Unchanged);
        }
        let Some(held) = tree.try_hold() else { return Ok(SettingsSave::Busy) };
        let gate = settings_gate();
        let told = self.settings_told.clone();
        match self.save_settings_with(&gate, &held) {
            // what was told before is not told every 5 seconds: the change stays, and the next look tries again
            Err(e) if told.as_ref() == Some(&e) => Ok(SettingsSave::Busy),
            other => other,
        }
    }

    /// The save of the settings where nothing follows that could write them later: the end of the program (also "Restart now" of an update), closing a vault and
    /// switching to another (CFG-094). It waits for the vault's tree lock as long as `wait` (the other saves at exit wait 30 seconds). When the lock is not free then, or
    /// the save fails for another reason, the changed settings are not dropped: they are kept in `rescue_dir`, on this device and outside the vault, with the settings
    /// they were changed from, and [`take_rescued`](Self::take_rescued) merges them at the next start. The error says where they are.
    pub fn save_settings_final(&mut self, rescue_dir: &Path, wait: std::time::Duration) -> Result<(), String> {
        if self.root.as_os_str().is_empty() || !self.settings_writable || (!self.settings_dirty() && self.settings_existed) {
            return Ok(());
        }
        let result = match self.tree_lock().hold_for(wait) {
            None => Err("The vault settings could not be saved: the sync was still changing files.".to_string()),
            Some(tree) => {
                let gate = settings_gate();
                self.save_settings_with(&gate, &tree).map(|_| ())
            }
        };
        match result {
            Ok(()) => Ok(()),
            Err(e) if !self.settings_dirty() => Err(e),
            Err(e) => match self.rescue_settings(rescue_dir) {
                Ok(file) => Err(format!("{e} The changed settings are kept in {} and are merged at the next start.", file.display())),
                Err(why) => Err(format!("{e} They could not be kept either: {why}")),
            },
        }
    }

    /// Keep the settings as changed here, with what they were changed from, in `dir` (one file for each vault; the file of an earlier exit that was not taken over is
    /// never replaced: this one gets another name next to it). An error means nothing was kept.
    pub fn rescue_settings(&mut self, dir: &Path) -> Result<PathBuf, String> {
        // the file this vault's data already has (taken over, or kept before in this run) is replaced by the new state, which holds its changes too; a save that
        // goes through removes it. A file of an earlier exit that was not taken over is not touched.
        let file = match &self.rescued {
            Some(own) => own.clone(),
            None => {
                let plain = rescue_file(dir, &self.root);
                if std::fs::symlink_metadata(&plain).is_ok() {
                    aside_name(&plain, "newer")
                } else {
                    plain
                }
            }
        };
        let ours = serde_json::to_value(&self.settings).map_err(|e| format!("the settings could not be written down: {e}"))?;
        let doc = serde_json::json!({"vault": self.root.to_string_lossy(), "base": self.settings_base, "ours": ours});
        let bytes = serde_json::to_vec_pretty(&doc).map_err(|e| e.to_string())?;
        crate::fsutil::ensure_private_dir(dir).map_err(|e| e.to_string())?;
        crate::fsutil::write_atomic_private(&file, &bytes).map_err(|e| e.to_string())?;
        self.rescued = Some(file.clone());
        Ok(file)
    }

    /// Take over what [`rescue_settings`](Self::rescue_settings) kept for this vault at an earlier exit: the settings as they were changed become the settings in memory
    /// and what they were changed from the base, so the next save merges them three ways with whatever the file holds now. Returns what to tell the person; the file
    /// is removed when they are saved. Only a file that is not there is silent: one that cannot be read or used is moved aside under another name (never over a file), and
    /// the message says where it is, so a later exit does not write over it.
    pub fn take_rescued(&mut self, dir: &Path) -> Option<String> {
        let mut said = self.take_rescued_plain(dir);
        // files kept under another name (a rescue that found the plain one there) are not merged: they are told, with where they are, until the person has dealt with them
        let others = newer_files(&rescue_file(dir, &self.root));
        if !others.is_empty() {
            let list = others.iter().map(|p| p.display().to_string()).collect::<Vec<_>>().join(", ");
            let more = format!("More settings kept at earlier exits were not merged: {list}.");
            said = Some(match said {
                Some(s) => format!("{s} {more}"),
                None => more,
            });
        }
        said
    }

    fn take_rescued_plain(&mut self, dir: &Path) -> Option<String> {
        let file = rescue_file(dir, &self.root);
        let bytes = match crate::fsutil::read(&file) {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return None,
            Err(e) => return Some(set_aside_rescue(&file, &format!("it could not be read: {e}"))),
        };
        let root = self.root.to_string_lossy().into_owned();
        let parsed: Result<(VaultSettings, Value), String> = (|| {
            let doc: Value = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
            if doc.get("vault").and_then(Value::as_str) != Some(root.as_str()) {
                return Err("it is of another vault".to_string());
            }
            let ours = doc.get("ours").cloned().filter(Value::is_object).ok_or("it has no changed settings")?;
            let base = doc.get("base").cloned().filter(Value::is_object).ok_or("it has no base settings")?;
            Ok((serde_json::from_value::<VaultSettings>(ours).map_err(|e| e.to_string())?, base))
        })();
        let (ours, base) = match parsed {
            Ok(both) => both,
            Err(why) => return Some(set_aside_rescue(&file, &why)),
        };
        if !self.settings_writable {
            return Some(format!("Settings changed when Shale was last closed could not be merged, the vault's settings file is of a newer Shale or cannot be read. They stay in {}.", file.display()));
        }
        self.settings = ours;
        self.settings_base = base;
        // (a stamp no file has: the first save reads the file again and merges)
        self.settings_stamp = Some(Vec::new());
        self.rescued = Some(file);
        Some("Settings that could not be saved when Shale was last closed were kept and are merged into the vault settings now.".into())
    }

    /// The save of the settings, under the caller's [`SettingsGate`] (a caller that loaded the file under the gate keeps it until
    /// here). The file is compared with the one that was loaded: when it is the same, the settings are written as they are (nothing
    /// when none was changed here); when another program or a sync changed it meanwhile, it is read again and only the keys changed here
    /// are applied to it. A key changed on both sides takes ours, and the other file is kept as `settings.json.conflict-<date>`
    /// and told in `notices`. A file of a newer Shale, or one that cannot be read, is left alone and the change stays in memory.
    pub fn save_settings_with(&mut self, _gate: &SettingsGate, tree: &TreeGuard) -> Result<SettingsSave, String> {
        tree.covers(&self.root).map_err(|e| e.to_string())?;
        if self.root.as_os_str().is_empty() || !self.settings_writable {
            return Ok(SettingsSave::Unchanged);
        }
        let result = self.save_settings_inner(tree);
        match &result {
            Err(e) if self.settings_told.as_ref() == Some(e) => {}
            Err(e) => self.settings_told = Some(e.clone()),
            Ok(_) => {
                self.settings_told = None;
                // what an earlier exit kept is in the file now
                if !self.settings_dirty() {
                    if let Some(file) = self.rescued.take() {
                        let _ = std::fs::remove_file(file);
                    }
                }
            }
        }
        result
    }

    /// The tries of [`save_settings_with`](Self::save_settings_with) (#1433): each reads the file once and writes only if the file still holds those bytes
    /// ([`save_settings_try`](Self::save_settings_try)); when another program saved it in between, the whole save is made again on its version, at most `NOTE_TRIES` times in all.
    /// The merge of every try starts from the settings as they were changed here (`self.settings` stays as it is until a write went through) and from the same base, so a value
    /// taken over from one foreign version is never counted as ours against a newer one. The notices for the copies that were made are pushed only when the save is through
    /// and name every copy; after the last try it is an error, the change stays in memory and is tried at the next save.
    fn save_settings_inner(&mut self, tree: &TreeGuard) -> Result<SettingsSave, String> {
        let mut copies: Vec<(PathBuf, Vec<String>)> = Vec::new();
        let kept = |copies: &[(PathBuf, Vec<String>)]| {
            if copies.is_empty() {
                String::new()
            } else {
                format!(" The other version(s) of the file are saved as {}.", copies.iter().map(|(c, _)| c.display().to_string()).collect::<Vec<_>>().join(", "))
            }
        };
        for _ in 0..crate::vault::NOTE_TRIES {
            match self.save_settings_try(tree, &mut copies) {
                Ok(Some(saved)) => {
                    for (copy, clash) in copies {
                        self.notices.push(format!("Another program or a sync changed the vault settings ({}) at the same time. Yours were kept; the other version is saved as {}.", clash.join(", "), copy.display()));
                    }
                    return Ok(saved);
                }
                Ok(None) => {}
                Err(e) => return Err(format!("{e}{}", kept(copies.as_slice()))),
            }
        }
        Err(format!("The vault settings were changed by another program again and again; nothing was written. This change is kept and is saved at the next save.{}", kept(copies.as_slice())))
    }

    /// One try of the save of the settings: `Ok(None)` when the file was saved by another program between the read and the replace (nothing of ours was written, its
    /// version stays; the caller tries again). The conflict copies it makes are added to `copies`.
    fn save_settings_try(&mut self, tree: &TreeGuard, copies: &mut Vec<(PathBuf, Vec<String>)>) -> Result<Option<SettingsSave>, String> {
        let path = self.checked(Self::settings_path(&self.root)).map_err(|e| format!("Could not save the vault settings: {e}"))?;
        let disk = match crate::fsutil::read(&path) {
            Ok(b) => Some(b),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(format!("Could not save the vault settings, the file cannot be read: {e}")),
        };
        let ours = serde_json::to_value(&self.settings).unwrap_or(Value::Null);
        let disk = match (damaged(&path), disk) {
            // still the damaged file that was read while the files were busy: it is kept under another name before ours takes its place (SYNC-166)
            (Some(seen), Some(now)) if now == seen && self.settings_stamp.as_ref() == Some(&seen) => match set_aside(tree, &path, &seen) {
                Aside::Kept(kept) => {
                    set_damaged(&path, None);
                    self.settings_stamp = None;
                    self.settings_existed = false;
                    self.notices.push(format!("The vault settings file was damaged and is kept as {}.", kept.display()));
                    None
                }
                Aside::Changed => return Ok(None),
                Aside::Failed(e) => return Err(format!("Could not save the vault settings, the damaged file could not be kept: {e}")),
            },
            (_, disk) => disk,
        };
        if disk == self.settings_stamp {
            if disk.is_some() && ours == self.settings_base {
                return Ok(Some(SettingsSave::Unchanged));
            }
            return self.write_settings(tree, &path, disk.as_deref(), self.settings.clone());
        }
        // the file is not the one that was loaded: another program or a sync changed it
        let Some(disk_bytes) = disk else {
            // it was deleted: ours is written, nothing is there to lose
            return self.write_settings(tree, &path, None, self.settings.clone());
        };
        let theirs = match parse::<VaultSettings>(&disk_bytes) {
            Ok((t, false)) => t,
            Ok((_, true)) => return Err(format!("The vault settings were changed by a newer Shale ({}); this change is kept until they can be merged and the file is left alone.", path.display())),
            Err(why) => return Err(format!("The vault settings ({}) were changed by another program and cannot be read ({why}); this change is kept and the file is left alone.", path.display())),
        };
        let theirs_json = serde_json::to_value(&theirs).unwrap_or(Value::Null);
        let (Value::Object(_), Value::Object(_), Value::Object(theirs_map)) = (&ours, &self.settings_base, &theirs_json) else {
            return Err("The vault settings could not be compared with the file.".into());
        };
        let mut clash = Vec::new();
        let Some(Value::Object(merged)) = merge_value("", Some(&self.settings_base), Some(&ours), Some(&theirs_json), &mut clash) else {
            return Err("The vault settings could not be merged with the file.".into());
        };
        if merged == *theirs_map {
            // nothing was changed here that the file does not have: it is taken over as it is, and not written
            let mut taken = theirs;
            taken.sync_people_dir();
            self.settings = taken;
            self.settings_stamp = Some(disk_bytes);
            self.settings_base = serde_json::to_value(&self.settings).unwrap_or(Value::Null);
            return Ok(Some(SettingsSave::Unchanged));
        }
        let mut merged_settings: VaultSettings = serde_json::from_value(Value::Object(merged)).map_err(|e| format!("The vault settings could not be merged with the file: {e}"))?;
        merged_settings.sync_people_dir();
        if !clash.is_empty() {
            // one copy for each version of the other file: a save that failed after this and is tried again finds its copy (CFG-097, #1534)
            let copy = keep_copy(&path, &disk_bytes, false).map_err(|e| format!("The vault settings were changed elsewhere and their copy could not be kept ({}); this change is kept and the file is left alone.", e.kind()))?;
            if !copies.iter().any(|(c, _)| *c == copy) {
                copies.push((copy, clash));
            }
        }
        // `self.settings`, the stamp and the base are set only when the write went through
        self.write_settings(tree, &path, Some(&disk_bytes), merged_settings)
    }

    /// Write `settings` over what is on disk (`disk`, the bytes that were read: `None` when there was no file), when it differs, only if the file still holds `disk`
    /// (`vault::write_file_bytes`, #1433), and then take it as the settings and as loaded. `Ok(None)`: another program saved the file meanwhile, nothing was written and
    /// nothing here changed. A file that was there at the read and is gone at the replace is an error (the change is saved anew at the next save, which finds no file).
    fn write_settings(&mut self, tree: &TreeGuard, path: &Path, disk: Option<&[u8]>, settings: VaultSettings) -> Result<Option<SettingsSave>, String> {
        let bytes = to_bytes(&settings);
        let wrote = disk != Some(bytes.as_slice());
        if wrote {
            if let Some(dir) = path.parent() {
                crate::fsutil::make_dirs_in(&self.root, dir).map_err(|e| format!("Could not save the vault settings: {e}"))?;
            }
            let rel = path.strip_prefix(&self.root).map_err(|_| "Could not save the vault settings: the file is not in the vault.".to_string())?;
            match crate::vault::write_file_bytes(tree, &self.root, rel, disk, &bytes) {
                Ok(crate::vault::BytesWrite::Written) => {}
                Ok(crate::vault::BytesWrite::Changed { copy }) => {
                    if let Some(copy) = copy {
                        tracing::warn!("the vault settings were changed by two programs at once; a version of one is kept as {}", self.root.join(copy).display());
                    }
                    return Ok(None);
                }
                Err(e) if disk.is_some() && e.kind() == std::io::ErrorKind::NotFound => return Err("Could not save the vault settings: the file was deleted meanwhile. This change is kept and is saved at the next save.".into()),
                Err(e) => return Err(format!("Could not save the vault settings: {e}")),
            }
            self.settings_existed = true;
        }
        self.settings = settings;
        self.settings_stamp = Some(bytes);
        self.settings_base = serde_json::to_value(&self.settings).unwrap_or(Value::Null);
        Ok(Some(if wrote { SettingsSave::Written } else { SettingsSave::Unchanged }))
    }
}

/// What the settings file of a vault says about a Paperless server (DMS-064, #1549): read only, nothing is written, no file is set aside and no tree lock or gate is taken. A link at `.shale`
/// or at the file is not followed, a file of `PEEK_LIMIT` bytes or more is not read whole, and a folder that is not there, a file that cannot be read or parsed and settings
/// that wait in `pending_dir` (`rescue_file`) cannot be judged: each is its own answer, and none lets a token go. A folder with nothing in it (a drive that is not mounted leaves
/// one) is not there, and a file of a newer Shale that does not name the server here cannot be judged (it may name it elsewhere).
pub fn peek_paperless(root: &Path, pending_dir: &Path, server: &str) -> crate::secrets::leaving::Verdict {
    use crate::secrets::leaving::Verdict;
    match std::fs::read_dir(root).map(|mut entries| entries.next().is_some()) {
        Ok(true) => {}
        Ok(false) => return Verdict::Missing,
        Err(_) if !root.is_dir() => return Verdict::Missing,
        Err(_) => return Verdict::Unreadable,
    }
    let rescue = rescue_file(pending_dir, root);
    if std::fs::symlink_metadata(&rescue).is_ok() || !newer_files(&rescue).is_empty() {
        return Verdict::Pending;
    }
    let linked = |p: &Path| std::fs::symlink_metadata(p).is_ok_and(|m| crate::fsutil::is_link(&m));
    let file = VaultData::settings_path(root);
    if linked(&root.join(".shale")) || linked(&file) {
        return Verdict::Unreadable;
    }
    match std::fs::symlink_metadata(&file) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Verdict::Unused,
        Err(_) => return Verdict::Unreadable,
        Ok(_) => {}
    }
    let Some(bytes) = crate::fsutil::read_small(&file, PEEK_LIMIT) else { return Verdict::Unreadable };
    let Ok((settings, newer)) = parse::<VaultSettings>(&bytes) else { return Verdict::Unreadable };
    // the same server as the keyring entry names it: the address as it is cleaned, whatever was typed by hand ("…/" at the end, a capital in the host)
    let url = settings.paperless.url.trim();
    let clean = |u: &str| crate::dms::settings::clean_address(u).unwrap_or_else(|_| u.to_string());
    if url == server || (!url.is_empty() && clean(url) == clean(server)) {
        Verdict::Uses
    } else if newer {
        Verdict::Unreadable
    } else {
        Verdict::Unused
    }
}

/// The most bytes of another vault's settings file that [`peek_paperless`] reads.
const PEEK_LIMIT: usize = 8 * 1024 * 1024;

/// The files kept beside `file` under another name by a rescue that found `file` there (`<name>.newer-<date>`).
fn newer_files(file: &Path) -> Vec<PathBuf> {
    let (Some(dir), Some(name)) = (file.parent(), file.file_name().map(|n| n.to_string_lossy().into_owned())) else { return vec![] };
    let prefix = format!("{name}.newer-");
    let mut out: Vec<PathBuf> = std::fs::read_dir(dir).into_iter().flatten().flatten().filter(|e| e.file_name().to_string_lossy().starts_with(&prefix)).map(|e| e.path()).collect();
    out.sort();
    out
}

/// A kept file of settings that cannot be used: moved next to itself under another name, never over a file. The words for the person.
fn set_aside_rescue(file: &Path, why: &str) -> String {
    let kept = aside_name(file, "unusable");
    match crate::fsutil::rename_noreplace(file, &kept) {
        Ok(()) => format!("Settings kept when Shale was last closed could not be used ({why}). The file was moved to {}.", kept.display()),
        Err(e) => format!("Settings kept when Shale was last closed could not be used ({why}) and the file could not be moved aside ({e}). It stays at {}.", file.display()),
    }
}

/// The file that keeps the changed settings of the vault at `root` (a hash of its path in the name; the file names the vault too).
pub(crate) fn rescue_file(dir: &Path, root: &Path) -> PathBuf {
    let hash = root.to_string_lossy().bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3));
    dir.join(format!("{hash:016x}.json"))
}

/// The three-way merge of one value (CFG-094): `base` is what was loaded, `ours` what is in memory and `theirs` what the file holds now. A value changed on one
/// side only is that side's; objects changed on both sides are merged key by key (so two add-ons, or two keys of one table, never clash); arrays and scalars are whole
/// values, and one changed on both sides to different values takes ours and is named in `clash` (its path, dots between the keys).
pub(crate) fn merge_value(path: &str, base: Option<&Value>, ours: Option<&Value>, theirs: Option<&Value>, clash: &mut Vec<String>) -> Option<Value> {
    if ours == base {
        return theirs.cloned();
    }
    if ours == theirs || theirs == base {
        return ours.cloned();
    }
    if let (Some(Value::Object(o)), Some(Value::Object(t))) = (ours, theirs) {
        let empty = Map::new();
        let b = match base {
            Some(Value::Object(b)) => b,
            _ => &empty,
        };
        let keys: std::collections::BTreeSet<&String> = o.keys().chain(t.keys()).chain(b.keys()).collect();
        let mut out = Map::new();
        for k in keys {
            let at = if path.is_empty() { k.clone() } else { format!("{path}.{k}") };
            if let Some(v) = merge_value(&at, b.get(k), o.get(k), t.get(k), clash) {
                out.insert(k.clone(), v);
            }
        }
        return Some(Value::Object(out));
    }
    clash.push(path.to_string());
    ours.cloned()
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAMAGED_TEXT: &str = "{ not json";

    /// A vault with a damaged settings file, and the path of that file.
    fn damaged_vault(tag: &str) -> (test_dir::TestDir, PathBuf) {
        let d = tmp(tag);
        std::fs::create_dir_all(d.join(".shale")).unwrap();
        let path = VaultData::settings_path(&d);
        std::fs::write(&path, DAMAGED_TEXT).unwrap();
        (d, path)
    }

    fn kept_copies(path: &Path) -> Vec<String> {
        std::fs::read_dir(path.parent().unwrap()).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().contains(".broken-")).map(|e| std::fs::read_to_string(e.path()).unwrap()).collect()
    }

    // spec: SYNC-166
    #[test]
    fn sync_166_a_damaged_file_stays_while_the_files_are_busy_and_a_later_load_keeps_it() {
        let (d, path) = damaged_vault("damaged-busy");
        let lock = crate::git::TreeLock::for_vault(&d).try_hold().expect("the files are free");
        let loaded = load::<VaultSettings>(&path);
        assert!(loaded.problem.is_some_and(|p| p.contains("busy")));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), DAMAGED_TEXT, "not moved");
        assert!(kept_copies(&path).is_empty());
        assert!(save(&path, &VaultSettings::default(), true).is_err(), "nothing is written over it while the files are busy");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), DAMAGED_TEXT);
        drop(lock);
        assert!(!load::<VaultSettings>(&path).existed);
        assert!(!path.exists());
        assert_eq!(kept_copies(&path), [DAMAGED_TEXT]);
    }

    // spec: SYNC-166
    #[test]
    fn sync_166_a_save_after_a_busy_load_keeps_the_damaged_file_before_it_writes() {
        let (d, path) = damaged_vault("damaged-save");
        let lock = crate::git::TreeLock::for_vault(&d).try_hold().expect("the files are free");
        let loaded = load::<VaultSettings>(&path);
        drop(lock);
        assert!(save(&path, &loaded.value, loaded.writable).unwrap());
        assert_eq!(kept_copies(&path), [DAMAGED_TEXT]);
        assert!(parse::<VaultSettings>(&std::fs::read(&path).unwrap()).is_ok());
    }

    // spec: SYNC-166
    #[test]
    fn sync_166_the_settings_of_the_window_keep_the_damaged_file_at_the_next_save() {
        let (d, path) = damaged_vault("damaged-window");
        let lock = crate::git::TreeLock::for_vault(&d).try_hold().expect("the files are free");
        let (mut data, problems) = VaultData::load(&d);
        assert!(problems.iter().any(|p| p.contains("busy")), "{problems:?}");
        drop(lock);
        data.settings.people_dir = "Friends".into();
        data.save_settings().unwrap();
        assert_eq!(kept_copies(&path), [DAMAGED_TEXT]);
        assert_eq!(load::<VaultSettings>(&path).value.people_dir, "Friends");
    }

    // spec: SYNC-166
    #[test]
    fn sync_166_a_good_file_that_replaced_the_damaged_one_is_not_moved_and_not_written_over() {
        let (d, path) = damaged_vault("damaged-replaced");
        let lock = crate::git::TreeLock::for_vault(&d).try_hold().expect("the files are free");
        let loaded = load::<VaultSettings>(&path);
        let good = to_bytes(&VaultSettings { people_dir: "Theirs".into(), ..VaultSettings::default() });
        std::fs::write(&path, &good).unwrap();
        // what a load does when the file changed between its read and the lock
        assert!(matches!(set_aside(&lock, &path, DAMAGED_TEXT.as_bytes()), Aside::Changed));
        drop(lock);
        assert!(save(&path, &loaded.value, loaded.writable).is_err(), "defaults never take the place of the good file");
        assert_eq!(std::fs::read(&path).unwrap(), good);
        assert!(kept_copies(&path).is_empty());
        assert_eq!(load::<VaultSettings>(&path).value.people_dir, "Theirs", "the good one is used");
        assert_eq!(load::<VaultSettings>(&path).problem, None);
    }

    // spec: SYNC-166
    #[test]
    fn sync_166_the_window_merges_its_change_into_the_good_file_that_replaced_the_damaged_one() {
        let (d, path) = damaged_vault("damaged-merge");
        let lock = crate::git::TreeLock::for_vault(&d).try_hold().expect("the files are free");
        let (mut data, _) = VaultData::load(&d);
        drop(lock);
        std::fs::write(&path, to_bytes(&VaultSettings { people_dir: "Theirs".into(), ..VaultSettings::default() })).unwrap();
        data.settings.bibliography = "Mine.bib".into();
        data.save_settings().unwrap();
        let now = load::<VaultSettings>(&path).value;
        assert_eq!((now.people_dir.as_str(), now.bibliography.as_str()), ("Theirs", "Mine.bib"));
        assert!(kept_copies(&path).is_empty(), "the good file was never moved aside");
    }

    fn tmp(tag: &str) -> test_dir::TestDir {
        test_dir::TestDir::new(&format!("vstate-{tag}"))
    }

    // spec: DMS-064
    #[test]
    fn dms_064_another_vaults_settings_say_unused_only_when_they_were_read_and_do_not_name_the_server() {
        use crate::secrets::leaving::Verdict;
        let server = "https://peek.dms064.example";
        let (vault, pending) = (test_dir::TestDir::new("peek-vault"), test_dir::TestDir::new("peek-pending"));
        let peek = || peek_paperless(vault.path(), pending.path(), server);
        assert_eq!(peek_paperless(&vault.join("gone"), pending.path(), server), Verdict::Missing);
        assert_eq!(peek(), Verdict::Missing, "an empty folder is what a drive that is not mounted leaves");
        std::fs::write(vault.join("Note.md"), "n").unwrap();
        assert_eq!(peek(), Verdict::Unused, "no settings file");
        std::fs::create_dir_all(vault.join(".shale")).unwrap();
        let file = VaultData::settings_path(vault.path());
        let write = |text: &str| std::fs::write(&file, text).unwrap();
        write("{\"version\":1,\"paperless\":{\"url\":\"https://elsewhere.dms064.example\"}}");
        assert_eq!(peek(), Verdict::Unused);
        for url in [server.to_string(), format!("{server}/"), format!("{server}/api")] {
            write(&format!("{{\"version\":1,\"paperless\":{{\"url\":\"{url}\"}}}}"));
            assert_eq!(peek(), Verdict::Uses, "{url}");
        }
        write("{\"version\":999}");
        assert_eq!(peek(), Verdict::Unreadable, "a newer Shale may name the server elsewhere");
        write("broken");
        assert_eq!(peek(), Verdict::Unreadable);
        write("{}");
        assert_eq!(peek(), Verdict::Unused);
        std::fs::write(rescue_file(pending.path(), vault.path()), "{}").unwrap();
        assert_eq!(peek(), Verdict::Pending);
    }

    // spec: CFG-006
    #[test]
    fn settings_migration_0_to_1_keeps_the_fields() {
        let (s, newer) = parse::<VaultSettings>(br#"{"people_dir": "Adressbuch", "sync": {"interval_minutes": 9}}"#).unwrap();
        assert!(!newer);
        assert_eq!(s.version, 1);
        assert_eq!(s.people_dir, "Adressbuch");
        assert_eq!(s.sync.interval_minutes, 9);
        assert!(s.sync.enabled);
    }

    // spec: SEC-047
    #[cfg(unix)]
    #[test]
    fn sec_047_the_settings_are_not_saved_through_a_link() {
        let d = tmp("linked-settings");
        let outside = tmp("linked-settings-outside");
        std::os::unix::fs::symlink(&*outside, d.join(".shale")).unwrap();
        let mut data = VaultData { root: d.to_path_buf(), settings_writable: true, state_writable: true, ..VaultData::default() };
        assert!(data.save().is_err());
        assert_eq!(std::fs::read_dir(&*outside).unwrap().count(), 0, "nothing reached the folder behind the link");
    }

    // spec: SEC-047, SEC-056, SEC-079
    #[test]
    fn sec_056_a_private_save_is_refused_through_a_linked_folder_and_nothing_is_written_behind_it() {
        let d = tmp("linked-undo");
        let outside = tmp("linked-undo-outside");
        if !crate::test_links::link_dir(&outside, &d.join("undo")) {
            return;
        }
        let err = save_private(&d, &d.join("undo").join("a.json"), &serde_json::json!({"version": 1}), true).unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::PermissionDenied);
        assert_eq!(std::fs::read_dir(&*outside).unwrap().count(), 0, "nothing reached the folder behind the link");
    }

    // spec: SEC-047, SEC-056, SEC-080
    #[test]
    fn sec_056_an_address_book_folder_with_shell_characters_or_a_way_out_is_left_out() {
        let bad = ["$(touch PWNED)", "People `id`", "a;b", "a|b", "a&b", "a<b", "a>b", "a\"b", "a'b", "../x", ".git", ".shale/x", "C:\\x"];
        for f in bad {
            let s = VaultSettings {
                address_books: vec![AddressBook { name: "X".into(), folder: f.into(), kind: BookKind::Own, ..Default::default() }, AddressBook { name: "Fine".into(), folder: "Kontakte".into(), kind: BookKind::Own, ..Default::default() }],
                ..VaultSettings::default()
            };
            assert_eq!(s.book_folders(), vec!["Kontakte".to_string()], "{f}");
            assert_eq!(s.new_contact_folder(), "Kontakte", "{f}");
        }
        let only_bad = VaultSettings { people_dir: "$(x)".into(), ..VaultSettings::default() };
        assert_eq!(only_bad.new_contact_folder(), crate::import::people::DEFAULT_DIR);
        assert!(only_bad.book_folders().is_empty());
        assert!(crate::git::ignore::folder_pattern("People $(touch PWNED)").is_none());
        assert_eq!(crate::git::ignore::folder_pattern("Kontakte").as_deref(), Some("/Kontakte/"));
    }

    // spec: SEC-048
    #[cfg(unix)]
    #[test]
    fn sec_048_a_private_save_makes_an_owner_only_file_in_an_owner_only_folder() {
        use std::os::unix::fs::PermissionsExt;
        let d = tmp("private-save");
        let p = d.join("undo").join("a.json");
        assert!(save_private(&d, &p, &serde_json::json!({"version": 1}), true).unwrap());
        assert_eq!(std::fs::metadata(&p).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(std::fs::metadata(p.parent().unwrap()).unwrap().permissions().mode() & 0o777, 0o700);
    }

    // spec: PPL-001, ZAM-060
    #[test]
    fn ppl_001_the_old_people_folder_setting_is_read_as_the_first_address_book_and_written_back_unchanged() {
        let (old, newer) = parse::<VaultSettings>(br#"{"version": 1, "people_dir": "Kontakte"}"#).unwrap();
        assert!(!newer);
        assert_eq!(old.books(), vec![AddressBook { name: "People".into(), folder: "Kontakte".into(), kind: BookKind::Own, ..Default::default() }]);
        assert_eq!(old.book_folders(), vec!["Kontakte".to_string()]);
        assert_eq!(old.new_contact_folder(), "Kontakte");
        let out = serde_json::to_string(&old).unwrap();
        assert!(!out.contains("address_books"), "a vault with only the old setting keeps its file as it was: {out}");
        // a fresh vault: the default folder
        assert_eq!(VaultSettings::default().book_folders(), vec!["Adressbuch".to_string()]);
        // the list wins once it is there, and the old key follows its first own book
        let (new, _) = parse::<VaultSettings>(br#"{"version": 1, "people_dir": "Old", "address_books": [{"name": "Zammad contacts", "folder": "Zammad-Kontakte/", "kind": "zammad"}, {"name": "Mine", "folder": " Kontakte "}, {"name": "Work", "folder": "Kontakte"}, {"name": "Empty", "folder": ""}]}"#).unwrap();
        assert_eq!(new.books().len(), 4);
        assert_eq!(new.books()[0].kind, BookKind::Zammad);
        assert_eq!(new.books()[1].kind, BookKind::Own, "no kind: own");
        assert_eq!(new.new_contact_folder(), "Kontakte", "the first own book, never a Zammad one");
        assert_eq!(new.book_folders(), vec!["Zammad-Kontakte".to_string(), "Kontakte".to_string()], "trimmed, no empty one, no repeat");
        let mut new = new;
        new.sync_people_dir();
        assert_eq!(new.people_dir, "Kontakte");
        let back: VaultSettings = serde_json::from_str(&serde_json::to_string(&new).unwrap()).unwrap();
        assert_eq!(back.address_books, new.address_books, "the list round-trips");
        // only Zammad books: the old setting stays the place for a new note
        let mut z = VaultSettings { address_books: vec![AddressBook { name: "Z".into(), folder: "Z".into(), kind: BookKind::Zammad, ..Default::default() }], people_dir: "Keep".into(), ..Default::default() };
        z.sync_people_dir();
        assert_eq!((z.new_contact_folder().as_str(), z.people_dir.as_str()), ("Keep", "Keep"));
    }

    // spec: EXT-114, ZAM-060
    #[test]
    fn ext_114_a_family_adds_its_book_once_with_its_name_and_folder_and_a_book_of_the_kind_is_kept() {
        let (mut old, _) = parse::<VaultSettings>(br#"{"version": 1, "people_dir": "Kontakte"}"#).unwrap();
        assert!(old.add_book(BookKind::Zammad, "Zammad contacts", "Zammad-Kontakte"));
        assert_eq!(
            old.books(),
            vec![
                AddressBook { name: "People".into(), folder: "Kontakte".into(), kind: BookKind::Own, ..Default::default() },
                AddressBook { name: "Zammad contacts".into(), folder: "Zammad-Kontakte".into(), kind: BookKind::Zammad, ..Default::default() }
            ]
        );
        assert_eq!(old.people_dir, "Kontakte", "the first own book is still the people folder");
        assert!(!old.add_book(BookKind::Zammad, "Zammad contacts", "Zammad-Kontakte"), "a book of kind zammad is there: nothing is added");
        assert_eq!(old.books().len(), 2);
        // a book of the kind under another name or folder counts, and stays as the person made it
        let mut other = VaultSettings {
            address_books: vec![
                AddressBook { name: "Mine".into(), folder: "Leute".into(), kind: BookKind::Own, ..Default::default() },
                AddressBook { name: "Support".into(), folder: "Support-Kontakte".into(), kind: BookKind::Zammad, ..Default::default() },
            ],
            ..Default::default()
        };
        assert!(!other.add_book(BookKind::Zammad, "Zammad contacts", "Zammad-Kontakte"));
        assert_eq!((other.address_books.len(), other.address_books[1].folder.as_str()), (2, "Support-Kontakte"));
        // a book the person removed is added again by the next write of the family (owner decision 2026-12-04)
        other.address_books.remove(1);
        assert!(other.add_book(BookKind::Zammad, "Zammad contacts", "Zammad-Kontakte"));
        assert_eq!(other.address_books[1].folder, "Zammad-Kontakte");
        // the kinds a manifest may name: a closed set
        assert_eq!((BookKind::of_decl("zammad"), BookKind::of_decl("own"), BookKind::of_decl("mail")), (Some(BookKind::Zammad), None, None));
    }

    // spec: EXT-193
    #[test]
    fn ext_193_a_carddav_book_is_a_kind_the_host_knows_and_is_stored_by_its_name() {
        assert_eq!(BookKind::of_decl("carddav"), Some(BookKind::Carddav));
        assert_eq!(BookKind::of_decl("CardDAV"), None, "the set is closed and exact");
        let (v, _) = parse::<VaultSettings>(br#"{"version": 1, "address_books": [{"name": "Mine", "folder": "Kontakte"}, {"name": "Server", "folder": "Server-Kontakte", "kind": "carddav"}]}"#).unwrap();
        assert_eq!(v.books()[1].kind, BookKind::Carddav);
        assert_eq!(v.new_contact_folder(), "Kontakte", "a book that is not own is never where a new contact goes (PPL-003)");
        assert!(serde_json::to_string(&v).unwrap().contains(r#""kind":"carddav""#));
    }

    // spec: EXT-115, ZAM-063
    #[test]
    fn ext_115_the_id_property_of_an_own_book_is_kept_in_the_book_and_left_out_while_empty() {
        let (s, _) = parse::<VaultSettings>(br#"{"version": 1, "people_dir": "Old", "address_books": [{"name": "Mine", "folder": "Kontakte", "id_property": "personalnummer"}, {"name": "Z", "folder": "Z", "kind": "zammad"}]}"#).unwrap();
        assert_eq!(s.books()[0].id_property, "personalnummer");
        assert_eq!(s.books()[1].id_property, "", "a book with none has none");
        let text = serde_json::to_string(&s).unwrap();
        assert_eq!(text.matches("id_property").count(), 1, "left out while empty: {text}");
        let (back, _) = parse::<VaultSettings>(text.as_bytes()).unwrap();
        assert_eq!(back.address_books, s.address_books, "the property round-trips");
        assert!(!serde_json::to_string(&VaultSettings::default()).unwrap().contains("id_property"));
    }

    // spec: TPL-040
    #[test]
    fn tpl_040_the_folder_rules_round_trip_a_file_without_them_loads_and_needs_no_version_bump() {
        // a file from before the setting: no rules, still version 1, and the key is not written
        let (old, newer) = parse::<VaultSettings>(br#"{"version": 1, "sync": {"interval_minutes": 9}}"#).unwrap();
        assert!(!newer);
        assert!(old.templates.folder_rules.is_empty());
        assert_eq!(VaultSettings::CURRENT, 1, "adding a field with a default is no new file version");
        assert!(serde_json::to_value(&old).unwrap().get("templates").is_none(), "left out of the file while there is no rule");
        // the rules as written in the file
        let json = br#"{"version": 1, "templates": {"folder_rules": [{"folder": "Work/Projects", "template": "Project"}, {"folder": "", "template": "addon/meeting"}, {"folder": "Half"}]}}"#;
        let (s, _) = parse::<VaultSettings>(json).unwrap();
        let rules = &s.templates.folder_rules;
        assert_eq!(rules.len(), 3);
        assert_eq!((rules[0].folder.as_str(), rules[0].template.as_str()), ("Work/Projects", "Project"));
        assert_eq!((rules[1].folder.as_str(), rules[1].template.as_str()), ("", "addon/meeting"));
        assert_eq!((rules[2].folder.as_str(), rules[2].template.as_str()), ("Half", ""), "a rule without a template loads and does nothing");
        // written back with the same keys, read again
        let v = serde_json::to_value(&s).unwrap();
        assert_eq!(v["templates"]["folder_rules"][0]["folder"], "Work/Projects");
        assert_eq!(v["templates"]["folder_rules"][0]["template"], "Project");
        let (back, _) = parse::<VaultSettings>(&serde_json::to_vec(&s).unwrap()).unwrap();
        assert_eq!(back.templates, s.templates);
        // ... also through a save of the vault's files
        let root = tmp("folder-rules");
        let p = VaultData::settings_path(&root);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        crate::fsutil::write_atomic(&p, json).unwrap();
        let (mut d, _) = VaultData::load(&root);
        d.settings.people_dir = "Q".into();
        d.save().unwrap();
        let (d, _) = VaultData::load(&root);
        assert_eq!(d.settings.templates, s.templates, "the rules survive a save of the other settings");
    }

    // spec: SYNC-020, CFG-006
    #[test]
    fn the_lfs_download_setting_defaults_to_on_demand_round_trips_and_needs_no_version_bump() {
        // a file from before the setting: on demand, still version 1
        let (old, newer) = parse::<VaultSettings>(br#"{"version": 1, "sync": {"interval_minutes": 9}}"#).unwrap();
        assert!(!newer);
        assert_eq!((old.version, old.sync.lfs_download), (1, LfsDownload::OnDemand));
        assert_eq!(VaultSettings::CURRENT, 1, "adding a field with a default is no new file version");
        // written as text, read back
        let mut s = VaultSettings::default();
        assert_eq!(serde_json::to_value(&s).unwrap()["sync"]["lfs_download"], "on_demand");
        s.sync.lfs_download = LfsDownload::Always;
        let json = serde_json::to_vec(&s).unwrap();
        assert_eq!(serde_json::to_value(&s).unwrap()["sync"]["lfs_download"], "always");
        assert_eq!(parse::<VaultSettings>(&json).unwrap().0.sync.lfs_download, LfsDownload::Always);
        // a value this Shale does not know acts as the default, keeps the file readable and is written back as it was
        let (odd, _) = parse::<VaultSettings>(br#"{"version": 1, "sync": {"lfs_download": "when_on_wifi", "interval_minutes": 9}}"#).unwrap();
        assert_eq!((&odd.sync.lfs_download, odd.sync.interval_minutes), (&LfsDownload::Other("when_on_wifi".into()), 9));
        assert!(!crate::git::lfs::pull_after_sync(&odd.sync.lfs_download, std::path::Path::new("/nonexistent")));
        let back: Value = serde_json::from_slice(&serde_json::to_vec(&odd).unwrap()).unwrap();
        assert_eq!(back["sync"]["lfs_download"], "when_on_wifi");
        // ... also through a save of the vault's files
        let root = tmp("lfs-unknown");
        let p = VaultData::settings_path(&root);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        crate::fsutil::write_atomic(&p, br#"{"version": 1, "sync": {"lfs_download": "when_on_wifi"}}"#).unwrap();
        let (mut d, _) = VaultData::load(&root);
        d.settings.people_dir = "Q".into();
        d.save().unwrap();
        let v: Value = serde_json::from_slice(&crate::fsutil::read(&p).unwrap()).unwrap();
        assert_eq!(v["sync"]["lfs_download"], "when_on_wifi");
        // the person changing the setting replaces it
        d.settings.sync.lfs_download = LfsDownload::OnDemand;
        d.save().unwrap();
        let v: Value = serde_json::from_slice(&crate::fsutil::read(&p).unwrap()).unwrap();
        assert_eq!(v["sync"]["lfs_download"], "on_demand");
    }

    fn file_tab(f: &str, pinned: bool) -> SavedTab {
        SavedTab { file: Some(f.into()), pinned, ..SavedTab::default() }
    }

    fn feed_tab(account: &str, feed: &str) -> SavedTab {
        SavedTab { feed: Some(crate::social::FeedRef::new(account, feed)), ..SavedTab::default() }
    }

    // spec: CFG-006
    #[test]
    fn state_migration_0_to_1_to_2_makes_one_tab_list() {
        let (s, newer) = parse::<VaultState>(br#"{"open_files": ["a.md"], "recent_tags": ["x"]}"#).unwrap();
        assert!(!newer);
        assert_eq!(s.version, 2);
        assert_eq!(s.tabs, vec![file_tab("a.md", false)]);
        assert_eq!(s.recent_tags, vec!["x".to_string()]);
    }

    // spec: SOC-024
    // spec: NAV-026, NAV-016
    #[test]
    fn an_old_state_file_with_two_lists_loads_as_one_ordered_tab_list() {
        let old = br#"{"version": 1, "open_files": ["a.md", "b.md", "c.md"], "pinned_files": ["b.md"],
            "open_feeds": [{"account": "x", "feed": "home"}], "future": 7}"#;
        let (s, _) = parse::<VaultState>(old).unwrap();
        assert_eq!(s.tabs, vec![file_tab("b.md", true), file_tab("a.md", false), file_tab("c.md", false), feed_tab("x", "home")]);
        let text = String::from_utf8(to_bytes(&s)).unwrap();
        assert!(text.contains("\"future\""), "unknown fields are kept");
        assert!(!text.contains("open_files") && !text.contains("pinned_files") && !text.contains("open_feeds"));
        // the saved list round-trips, with pins and Feeds tabs in place
        let mixed = VaultState { tabs: vec![file_tab("d.canvas", true), feed_tab("x", "home"), file_tab("a.md", false)], ..VaultState::default() };
        let (back, _) = parse::<VaultState>(&to_bytes(&mixed)).unwrap();
        assert_eq!(back.tabs, mixed.tabs);
    }

    // spec: NAV-026
    #[test]
    fn panes_round_trip_and_a_file_without_panes_has_none_and_needs_no_version_bump() {
        let (old, newer) = parse::<VaultState>(br#"{"version": 2, "tabs": [{"file": "a.md"}]}"#).unwrap();
        assert!(!newer);
        assert_eq!((old.version, old.panes.len(), old.focused_pane), (2, 0, 0));
        assert_eq!(old.tabs, vec![file_tab("a.md", false)]);
        let two = VaultState {
            tabs: vec![file_tab("a.md", false)],
            panes: vec![SavedPane { tabs: vec![file_tab("a.md", false), file_tab("b.md", true)], active: 1, weight: 0.25, ..Default::default() }, SavedPane { tabs: vec![feed_tab("x", "home")], weight: 0.75, ..Default::default() }],
            focused_pane: 1,
            ..VaultState::default()
        };
        let (back, _) = parse::<VaultState>(&to_bytes(&two)).unwrap();
        assert_eq!(back, two);
        assert_eq!(back.version, 2);
        // a pane written by a newer Shale keeps its unknown fields
        let (s, _) = parse::<VaultState>(br#"{"version": 2, "panes": [{"tabs": [], "split": "v"}]}"#).unwrap();
        assert!(String::from_utf8(to_bytes(&s)).unwrap().contains("\"split\""));
    }

    // spec: TEX-016
    #[test]
    fn the_last_latex_export_choice_is_saved_and_a_file_without_it_needs_no_version_bump() {
        let (old, _) = parse::<VaultState>(br#"{"version": 2}"#).unwrap();
        assert_eq!((old.version, old.latex_export.clone()), (2, LatexExport::default()));
        assert!(!old.latex_export.latex && old.latex_export.set.is_empty() && old.latex_export.kind.is_empty() && !old.latex_export.setup_seen);
        let chosen = VaultState { latex_export: LatexExport { latex: true, set: "tuda".into(), kind: "thesis".into(), setup_seen: true }, ..VaultState::default() };
        let (back, _) = parse::<VaultState>(&to_bytes(&chosen)).unwrap();
        assert_eq!(back.latex_export, chosen.latex_export);
        assert!(String::from_utf8(to_bytes(&chosen)).unwrap().contains("\"latex_export\""));
    }

    // spec: CFG-007, NAV-026
    #[test]
    fn unknown_fields_in_a_saved_tab_are_kept() {
        let (s, _) = parse::<VaultState>(br#"{"version": 2, "tabs": [{"file": "a.md", "zoom": 4}]}"#).unwrap();
        assert!(String::from_utf8(to_bytes(&s)).unwrap().contains("\"zoom\""));
    }

    // spec: NAV-038, NAV-039
    #[test]
    fn the_cursor_the_scroll_and_the_reading_view_of_a_tab_round_trip_and_a_file_without_them_loads() {
        let s = VaultState { tabs: vec![SavedTab { file: Some("a.md".into()), cursor: Some([7, 3]), scroll: Some(240), reading: true, ..SavedTab::default() }, file_tab("b.md", false)], ..VaultState::default() };
        let text = String::from_utf8(to_bytes(&s)).unwrap();
        assert!(text.contains("\"scroll\": 240") && text.contains("\"reading\": true"), "{text}");
        assert_eq!(text.matches("\"cursor\"").count(), 1, "a tab without a cursor writes none: {text}");
        assert_eq!(text.matches("\"reading\"").count(), 1);
        let (back, _) = parse::<VaultState>(text.as_bytes()).unwrap();
        assert_eq!(back, s);
        // a file from before has none of them, and the tab loads as it was (no version change, CFG-007)
        let (old, newer) = parse::<VaultState>(br#"{"version": 2, "tabs": [{"file": "a.md", "pinned": true}]}"#).unwrap();
        assert!(!newer);
        assert_eq!(old.tabs, vec![file_tab("a.md", true)]);
        assert_eq!(old.tabs[0].cursor, None);
        assert_eq!(old.tabs[0].scroll, None);
        assert!(!old.tabs[0].reading);
        assert_eq!(old.version, VaultState::CURRENT);
    }

    // spec: NAV-044, NAV-045, NAV-046, NAV-047, NAV-074
    #[test]
    fn the_view_of_a_tab_round_trips_a_file_without_it_loads_and_an_unknown_view_is_kept() {
        let view = |v: &str| SavedTab { view: Some(v.into()), ..SavedTab::default() };
        let tabs = vec![
            SavedTab { mail: Some(SavedMail { account: "a1".into(), folder: "INBOX".into(), uid: Some(7), ..Default::default() }), pinned: true, ..view(SavedTab::MAIL) },
            SavedTab { calendar: Some(SavedCalendar { mode: "week".into(), day: 20_000, ..Default::default() }), ..view(SavedTab::CALENDAR) },
            SavedTab { tasks: Some(SavedTasks { query: "#home".into(), show_done: true, only_due: false, ..Default::default() }), ..view(SavedTab::TASKS) },
            SavedTab { graph: Some(SavedGraph { hide_missing: true, hide_orphans: false, ..Default::default() }), ..view(SavedTab::GRAPH) },
            SavedTab { unlinked: Some(SavedUnlinked { mode: "no-backlinks".into(), sort: String::new(), ..Default::default() }), ..view(SavedTab::UNLINKED) },
            view(SavedTab::SETTINGS_FILE),
            file_tab("a.md", false),
        ];
        let s = VaultState { tabs, ..VaultState::default() };
        let text = String::from_utf8(to_bytes(&s)).unwrap();
        assert_eq!(text.matches("\"view\"").count(), 6, "only the tabs of a view have one: {text}");
        assert_eq!(text.matches("\"mode\": \"no-backlinks\"").count() + text.matches("\"sort\"").count(), 1, "an empty name (the default) is not written: {text}");
        assert_eq!(text.matches("\"mail\": {").count(), 1);
        let (back, newer) = parse::<VaultState>(text.as_bytes()).unwrap();
        assert!(!newer);
        assert_eq!(back, s);
        // a file from before has none of them (no version change, CFG-007); a view from a newer Shale and its fields are kept
        let (old, _) = parse::<VaultState>(br#"{"version": 2, "tabs": [{"file": "a.md"}]}"#).unwrap();
        assert_eq!(old.tabs[0].view, None);
        assert!(old.tabs[0].mail.is_none() && old.tabs[0].calendar.is_none());
        let (odd, _) = parse::<VaultState>(br#"{"version": 2, "tabs": [{"view": "kanban", "zoom": 2}, {"view": "mail", "mail": {"account": "x", "folder": "F", "star": 1}}]}"#).unwrap();
        assert_eq!(odd.tabs[0].view.as_deref(), Some("kanban"));
        let again = String::from_utf8(to_bytes(&odd)).unwrap();
        assert!(again.contains("\"zoom\"") && again.contains("\"star\""), "{again}");
    }

    // spec: EXT-122
    #[test]
    fn ext_122_the_saved_tree_folds_are_bounded_and_a_damaged_entry_costs_only_itself() {
        use crate::addon_ui::tree::draw::MAX_VIEWS;
        use crate::addon_ui::tree::folds::{MAX_FOLDS, MAX_KEY};
        use serde_json::json;
        let many: Vec<String> = (0..MAX_FOLDS + 50).map(|i| format!("k{i}")).collect();
        let mut views = serde_json::Map::new();
        views.insert("zammad/ticket".into(), json!(["a", 5, null, "b", "x".repeat(MAX_KEY + 2)]));
        views.insert("text".into(), json!("not a list"));
        views.insert("object".into(), json!({"k": 1}));
        views.insert("long".into(), json!(many));
        views.insert("y".repeat(MAX_KEY + 1), json!(["a"]));
        let text = json!({"version": 2, "tree_folds": views, "future": 1}).to_string();
        let (s, newer) = parse::<VaultState>(text.as_bytes()).unwrap();
        assert!(!newer);
        assert_eq!(s.tree_folds["zammad/ticket"], ["a", "b"], "what is no text or too long is dropped");
        assert!(!s.tree_folds.contains_key("text") && !s.tree_folds.contains_key("object"));
        assert!(s.tree_folds.keys().all(|k| k.chars().count() <= MAX_KEY));
        assert_eq!(s.tree_folds["long"].len(), MAX_FOLDS, "a list is cut at the bound");
        // more views than the bound
        let flood: serde_json::Map<String, serde_json::Value> = (0..MAX_VIEWS * 2).map(|i| (format!("v{i:03}"), json!(["a"]))).collect();
        let (f, _) = parse::<VaultState>(json!({"version": 2, "tree_folds": flood}).to_string().as_bytes()).unwrap();
        assert_eq!(f.tree_folds.len(), MAX_VIEWS);
        assert_eq!(s.other.get("future"), Some(&json!(1)), "an unknown field is kept");
        // a field that is no object, and a file from before the field
        let (s, _) = parse::<VaultState>(br#"{"version": 2, "tree_folds": [1]}"#).unwrap();
        assert!(s.tree_folds.is_empty());
        let (s, _) = parse::<VaultState>(br#"{"version": 2}"#).unwrap();
        assert!(s.tree_folds.is_empty() && !String::from_utf8(to_bytes(&s)).unwrap().contains("tree_folds"), "an empty field is not written");
        // what is written is read back
        let kept = VaultState { tree_folds: BTreeMap::from([("zammad/ticket".to_string(), vec!["a:Work".to_string()])]), ..VaultState::default() };
        assert_eq!(parse::<VaultState>(&to_bytes(&kept)).unwrap().0.tree_folds, kept.tree_folds);
    }

    // spec: EXT-046
    #[test]
    fn ext_046_a_saved_tab_of_a_source_view_is_stored_by_its_key_and_the_old_strings_still_load() {
        use crate::registry::Key;
        let key = |t: &str| Key::parse(t).unwrap();
        // a built-in source is stored by its bare name, as before the registry; any other by its whole key
        assert_eq!(SavedTab::of_source(&key("shale/mail")).view.as_deref(), Some(SavedTab::MAIL));
        assert_eq!(SavedTab::of_source(&key("shale/calendar")).view.as_deref(), Some(SavedTab::CALENDAR));
        assert_eq!(SavedTab::of_source(&key("mail-extra/inbox")).view.as_deref(), Some("mail-extra/inbox"));
        // the strings of before the registry read as the keys of the built-in views
        let (old, _) = parse::<VaultState>(br#"{"version": 2, "tabs": [{"view": "mail"}, {"view": "settings_file"}, {"view": "mail-extra/inbox"}, {"file": "a.md"}, {"view": "Not A Key"}]}"#).unwrap();
        let keys: Vec<Option<String>> = old.tabs.iter().map(|t| t.view_key().map(|k| k.to_string())).collect();
        assert_eq!(keys, vec![Some("shale/mail".into()), Some("shale/settings_file".into()), Some("mail-extra/inbox".into()), None, None]);
        // what is written is what an older Shale reads
        let text = String::from_utf8(to_bytes(&VaultState { tabs: vec![SavedTab::of_source(&key("shale/mail"))], ..VaultState::default() })).unwrap();
        assert!(text.contains("\"view\": \"mail\""), "{text}");
    }

    // spec: EXT-046
    #[test]
    fn ext_046_a_saved_tab_of_a_source_that_is_not_registered_survives_load_and_save_unchanged() {
        let json = br#"{"version": 2, "tabs": [
            {"file": "a.md"},
            {"view": "mail-extra/inbox", "pinned": true, "mail-extra": {"folder": "INBOX", "uid": 7}, "zoom": 2},
            {"view": "kanban"}
        ], "panes": [{"tabs": [{"view": "mail-extra/inbox", "mail-extra": {"folder": "INBOX"}}], "active": 0, "weight": 1.0}]}"#;
        let (s, newer) = parse::<VaultState>(json).unwrap();
        assert!(!newer);
        assert!(!crate::sidebar_sources::sources().contains(&s.tabs[1].view_key().unwrap()), "the source is not registered");
        assert_eq!(s.tabs.len(), 3, "no tab is dropped and the file does not fail");
        let written: Value = serde_json::from_slice(&to_bytes(&s)).unwrap();
        let before: Value = serde_json::from_slice(json).unwrap();
        for (path, ix) in [("tabs", 1), ("tabs", 2)] {
            assert_eq!(written[path][ix], before[path][ix]);
        }
        assert_eq!(written["panes"][0]["tabs"][0], before["panes"][0]["tabs"][0]);
        let (again, _) = parse::<VaultState>(&to_bytes(&s)).unwrap();
        assert_eq!(again, s);
    }

    // spec: NAV-040
    #[test]
    fn the_toolbar_colours_are_saved_as_hex_and_an_unreadable_value_falls_back_to_the_default() {
        let mut s = VaultState::default();
        assert_eq!(s.toolbar_colours(), [DEFAULT_HIGHLIGHT, DEFAULT_FONT]);
        assert!(!String::from_utf8(to_bytes(&s)).unwrap().contains("colour"), "nothing is written until a colour was picked");
        s.set_toolbar_colours([[0x39, 0xFF, 0x14], DEFAULT_FONT]);
        let text = String::from_utf8(to_bytes(&s)).unwrap();
        assert!(text.contains("\"highlight_colour\": \"#39FF14\"") && text.contains("\"font_colour\": \"#E53E3E\""), "{text}");
        let (back, _) = parse::<VaultState>(text.as_bytes()).unwrap();
        assert_eq!(back.toolbar_colours(), [[0x39, 0xFF, 0x14], DEFAULT_FONT]);
        let (bad, _) = parse::<VaultState>(br##"{"version": 2, "highlight_colour": "green", "font_colour": "#12345"}"##).unwrap();
        assert_eq!(bad.toolbar_colours(), [DEFAULT_HIGHLIGHT, DEFAULT_FONT]);
        // not a text: the state still loads; a colour with an alpha part is not one of ours
        let (bad, _) = parse::<VaultState>(br##"{"version": 2, "highlight_colour": 5, "font_colour": "#11223344"}"##).unwrap();
        assert_eq!(bad.toolbar_colours(), [DEFAULT_HIGHLIGHT, DEFAULT_FONT]);
    }

    // spec: CFG-006, VAULT-004
    #[test]
    fn vault_files_round_trip_and_unchanged_files_are_not_rewritten() {
        let root = tmp("roundtrip");
        let (mut d, problems) = VaultData::load(&root);
        assert!(problems.is_empty());
        d.settings.people_dir = "Leute".into();
        d.settings.sync.commit_prefix = "[notes] ".into();
        d.state.tabs = vec![file_tab("Welcome.md", false)];
        d.save().unwrap();
        let text = crate::fsutil::read_to_string(VaultData::settings_path(&root)).unwrap();
        assert!(text.contains("\"version\": 1"), "{text}");
        let mtime = std::fs::metadata(VaultData::settings_path(&root)).unwrap().modified().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        let (mut again, _) = VaultData::load(&root);
        assert_eq!(again.settings, d.settings);
        assert_eq!(again.state, d.state);
        again.save().unwrap();
        assert_eq!(std::fs::metadata(VaultData::settings_path(&root)).unwrap().modified().unwrap(), mtime);
    }

    // spec: CFG-007
    #[test]
    fn unknown_fields_are_written_back_unchanged() {
        let root = tmp("unknown");
        let p = VaultData::settings_path(&root);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        crate::fsutil::write_atomic(&p, br#"{"version": 1, "people_dir": "P", "future": {"a": [1, 2]}, "sync": {"enabled": false, "later": true}}"#).unwrap();
        let (mut d, _) = VaultData::load(&root);
        assert!(!d.settings.sync.enabled);
        d.settings.people_dir = "Q".into();
        d.save().unwrap();
        let v: Value = serde_json::from_slice(&crate::fsutil::read(&p).unwrap()).unwrap();
        assert_eq!(v["future"], serde_json::json!({"a": [1, 2]}));
        assert_eq!(v["sync"]["later"], Value::Bool(true));
        assert_eq!(v["people_dir"], "Q");
    }

    // spec: CFG-007
    #[test]
    fn a_file_from_a_newer_shale_is_used_but_never_overwritten() {
        let root = tmp("newer");
        let p = VaultData::settings_path(&root);
        let original = br#"{"version": 99, "people_dir": "Kontakte", "sync": {"enabled": false}}"#;
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        crate::fsutil::write_atomic(&p, original).unwrap();
        let (mut d, problems) = VaultData::load(&root);
        assert_eq!(problems.len(), 1, "{problems:?}");
        assert!(problems[0].contains("newer"));
        assert_eq!(d.settings.people_dir, "Kontakte");
        assert!(!d.settings_writable());
        d.settings.people_dir = "x".into();
        d.save().unwrap();
        assert_eq!(std::fs::read(&p).unwrap(), original);
    }

    // spec: CFG-004
    #[test]
    fn a_broken_file_is_kept_aside_and_defaults_are_used() {
        let root = tmp("broken");
        let p = VaultData::state_path(&root);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        crate::fsutil::write_atomic(&p, b"{ not json").unwrap();
        let (mut d, problems) = VaultData::load(&root);
        assert_eq!(problems.len(), 1);
        assert_eq!(d.state, VaultState::default());
        let kept: Vec<_> = std::fs::read_dir(root.join(".shale")).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).filter(|n| n.starts_with("state.json.broken-")).collect();
        assert_eq!(kept.len(), 1, "{kept:?}");
        assert_eq!(std::fs::read(root.join(".shale").join(&kept[0])).unwrap(), b"{ not json");
        assert!(problems[0].contains(&kept[0]));
        // a wrong type is broken too
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        crate::fsutil::write_atomic(&p, br#"{"version": 2, "tabs": 5}"#).unwrap();
        let (_, problems) = VaultData::load(&root);
        assert_eq!(problems.len(), 1);
        d.state.recent_tags = vec!["t".into()];
        d.save_state_checked(&NothingPrivate).unwrap();
        assert!(p.exists());
    }

    // spec: CFG-004
    #[test]
    fn a_broken_settings_file_is_kept_aside_too_and_never_overwritten() {
        let root = tmp("broken-settings");
        let p = VaultData::settings_path(&root);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        crate::fsutil::write_atomic(&p, b"{ \"sync\": [oops").unwrap();
        let (mut d, problems) = VaultData::load(&root);
        assert_eq!(problems.len(), 1, "{problems:?}");
        assert_eq!(d.settings, VaultSettings::default());
        let kept: Vec<_> = std::fs::read_dir(root.join(".shale")).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).filter(|n| n.starts_with("settings.json.broken-")).collect();
        assert_eq!(kept.len(), 1, "{kept:?}");
        assert_eq!(std::fs::read(root.join(".shale").join(&kept[0])).unwrap(), b"{ \"sync\": [oops");
        // the next save writes the defaults to the path and leaves the kept file alone
        d.settings.people_dir = "x".into();
        d.save().unwrap();
        assert_eq!(std::fs::read(root.join(".shale").join(&kept[0])).unwrap(), b"{ \"sync\": [oops");
    }

    // spec: PPL-001, ZAM-060
    #[test]
    fn ppl_001_a_loaded_list_wins_over_an_old_people_dir_in_memory_and_the_file_is_left_alone() {
        let d = test_dir::TestDir::new("books-load");
        let p = VaultData::settings_path(&d);
        let text = br#"{"version": 1, "people_dir": "Old", "address_books": [{"name": "Z", "folder": "Zammad-Kontakte", "kind": "zammad"}, {"name": "Mine", "folder": " Kontakte/ "}]}"#;
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        crate::fsutil::write_atomic(&p, text).unwrap();
        let (mut data, _) = VaultData::load(&d);
        assert_eq!(data.settings.people_dir, "Kontakte");
        assert_eq!(std::fs::read(&p).unwrap(), text, "loading does not rewrite the file");
        // a list that git sync brings later is taken the same way
        let newer = br#"{"version": 1, "people_dir": "Old", "address_books": [{"name": "Mine", "folder": "Leute"}]}"#;
        crate::fsutil::write_atomic(&p, newer).unwrap();
        data.reload_settings();
        assert_eq!(data.settings.people_dir, "Leute");
        assert_eq!(std::fs::read(&p).unwrap(), newer);
    }

    // spec: CFG-006
    #[test]
    fn reload_settings_reads_what_git_sync_brought_and_reports_a_broken_file() {
        let root = tmp("reload");
        let (mut d, _) = VaultData::load(&root);
        assert!(!d.settings_existed);
        let p = VaultData::settings_path(&root);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        crate::fsutil::write_atomic(&p, br#"{"version": 1, "people_dir": "Kontakte"}"#).unwrap();
        assert!(d.reload_settings().is_none());
        assert_eq!(d.settings.people_dir, "Kontakte");
        assert!(d.settings_existed && d.settings_writable());
        // a file of a newer Shale is used, not writable, and reported
        crate::fsutil::write_atomic(&p, br#"{"version": 99, "people_dir": "Neu"}"#).unwrap();
        assert!(d.reload_settings().unwrap().contains("newer"));
        assert_eq!(d.settings.people_dir, "Neu");
        assert!(!d.settings_writable());
        // a broken one is kept aside and the defaults are used
        crate::fsutil::write_atomic(&p, b"{ nope").unwrap();
        assert!(d.reload_settings().unwrap().contains("settings.json.broken-"));
        assert_eq!(d.settings, VaultSettings::default());
        // no vault open: nothing to read
        let mut none = VaultData::default();
        assert!(none.reload_settings().is_none());
    }

    // spec: CFG-008
    #[test]
    fn legacy_fields_fill_only_files_the_vault_did_not_have() {
        let old = LegacyVaultFields { people_dir: Some("Adressbuch".into()), open_files: Some(vec!["a.md".into()]), last_import_folder: Some("In".into()), recent_tags: Some(vec!["t".into()]) };
        let fresh = tmp("legacy-fresh");
        let (mut d, _) = VaultData::load(&fresh);
        assert!(d.adopt_legacy(&old));
        assert_eq!(d.settings.people_dir, "Adressbuch");
        assert_eq!(d.state.tabs, vec![file_tab("a.md", false)]);
        assert_eq!(d.state.last_import_folder, "In");
        let had = tmp("legacy-had");
        std::fs::create_dir_all(VaultData::settings_path(&had).parent().unwrap()).unwrap();
        crate::fsutil::write_atomic(&VaultData::settings_path(&had), br#"{"version": 1, "people_dir": "Mine"}"#).unwrap();
        let (mut d, _) = VaultData::load(&had);
        d.adopt_legacy(&old);
        assert_eq!(d.settings.people_dir, "Mine");
        assert_eq!(d.state.recent_tags, vec!["t".to_string()]);
    }

    /// A vault whose settings file holds `text`, loaded.
    fn vault_with(tag: &str, text: &str) -> (test_dir::TestDir, VaultData) {
        let root = tmp(tag);
        let p = VaultData::settings_path(&root);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        crate::fsutil::write_atomic(&p, text.as_bytes()).unwrap();
        let (d, _) = VaultData::load(&root);
        (root, d)
    }

    fn on_disk(root: &Path) -> Value {
        serde_json::from_slice(&crate::fsutil::read(VaultData::settings_path(root)).unwrap()).unwrap()
    }

    // spec: CFG-094
    #[test]
    fn cfg_094_a_save_that_changed_no_setting_does_not_write_back_an_older_copy_over_what_a_sync_brought() {
        let (root, mut d) = vault_with("sync-revert", r#"{"version": 1, "bibliography": "old.bib"}"#);
        // a sync merges another device's settings into the file
        crate::fsutil::write_atomic(&VaultData::settings_path(&root), br#"{"version": 1, "bibliography": "new.bib"}"#).unwrap();
        // the tab changed: only the state is different here
        d.state.tabs = vec![file_tab("a.md", false)];
        d.save().unwrap();
        assert_eq!(on_disk(&root)["bibliography"], "new.bib", "the older copy in memory must not revert the file");
        // (the line that undoes the fix: in `save_settings_inner` write `self.settings` whatever the file holds, as the old `save` did)
        assert_eq!(d.settings.bibliography, "new.bib");
    }

    // spec: CFG-094
    #[test]
    fn cfg_094_a_save_where_no_setting_changed_and_the_file_is_as_loaded_makes_no_write_at_all() {
        use shale_fsio::fault::{self, Fault, Step};
        // a file that is not the text Shale writes for these settings (one line, no final newline): a write would reformat it, and every write goes through a temporary file
        let text = r#"{"version": 1, "bibliography": "old.bib"}"#;
        let (root, mut d) = vault_with("no-write", text);
        let gate = settings_gate();
        // the steps of a write fail: a save that tried one would end in an error
        let armed = fault::arm(Step::OpenTemp, 0, Fault::Error);
        fault::also(Step::Rename, 0, Fault::Error);
        // (the line that makes it fail: the early `return Ok(SettingsSave::Unchanged);` of `if disk.is_some() && ours == self.settings_base` in `save_settings_inner`)
        let saved = d.save_settings_with(&gate, crate::git::TreeGuard::shared_test());
        let seen = fault::seen();
        drop(armed);
        assert!(matches!(saved, Ok(SettingsSave::Unchanged)), "{saved:?}");
        assert!(!seen.contains(&Step::OpenTemp) && !seen.contains(&Step::Rename), "no write was tried: {seen:?}");
        assert_eq!(std::fs::read(VaultData::settings_path(&root)).unwrap(), text.as_bytes(), "the file is as it was");
        // the same fault does stop a save that has something to write, so it covers the write
        d.settings.bibliography = "new.bib".into();
        let armed = fault::arm(Step::OpenTemp, 0, Fault::Error);
        let saved = d.save_settings_with(&gate, crate::git::TreeGuard::shared_test());
        let seen = fault::seen();
        drop(armed);
        assert!(saved.is_err() && seen.contains(&Step::OpenTemp), "{saved:?} {seen:?}");
        assert_eq!(std::fs::read(VaultData::settings_path(&root)).unwrap(), text.as_bytes(), "and nothing was written then either");
    }

    // spec: CFG-094
    #[test]
    fn cfg_094_a_setting_changed_here_is_merged_into_the_file_another_program_changed_and_both_stay() {
        let (root, mut d) = vault_with("merge", r#"{"version": 1, "bibliography": "old.bib", "print_font": "A"}"#);
        crate::fsutil::write_atomic(&VaultData::settings_path(&root), br#"{"version": 1, "bibliography": "old.bib", "print_font": "A", "print_font_sans": "Theirs"}"#).unwrap();
        d.settings.bibliography = "mine.bib".into();
        d.save_settings().unwrap();
        let v = on_disk(&root);
        assert_eq!((&v["bibliography"], &v["print_font_sans"]), (&Value::from("mine.bib"), &Value::from("Theirs")), "{v}");
        assert!(d.notices.is_empty(), "no key was changed on both sides");
        assert!(!std::fs::read_dir(root.join(".shale")).unwrap().any(|e| e.unwrap().file_name().to_string_lossy().contains(".conflict-")));
    }

    /// The conflict copies of the settings in `root`, by text.
    fn settings_copies(root: &Path) -> Vec<String> {
        let mut texts: Vec<String> = std::fs::read_dir(root.join(".shale"))
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|n| n.contains(".conflict-"))
            .map(|n| std::fs::read_to_string(root.join(".shale").join(n)).unwrap())
            .collect();
        texts.sort();
        texts
    }

    // spec: DATA-032, CFG-094
    #[test]
    fn data_032_settings_that_another_program_saves_between_the_read_and_the_replace_are_merged_again_and_both_stay() {
        use crate::vault::race_tests::{hidden_in, saves, their_moments};
        for plain in [false, true] {
            let (root, mut d) = vault_with(&format!("d32-merge-{plain}"), r#"{"version": 1, "bibliography": "old.bib", "print_font": "A"}"#);
            let file = VaultData::settings_path(&root);
            if !plain && !shale_fsio::exchange_supported(file.parent().unwrap()) {
                continue;
            }
            d.settings.bibliography = "mine.bib".into();
            // the break: in `write_settings` replace the `write_file_bytes(...)` call by `crate::fsutil::write_atomic(path, &bytes)?` (the unchecked write, answer `Written`): "Theirs" is gone
            let armed = their_moments(&file, &[saves(r#"{"version": 1, "bibliography": "old.bib", "print_font": "A", "print_font_sans": "Theirs"}"#)], plain, 0);
            d.save_settings().unwrap();
            drop(armed);
            let v = on_disk(&root);
            assert_eq!((&v["bibliography"], &v["print_font_sans"]), (&Value::from("mine.bib"), &Value::from("Theirs")), "plain {plain}: {v}");
            assert_eq!(d.settings.print_font_sans, "Theirs", "what is in memory is what is on disk");
            assert!(d.notices.is_empty() && settings_copies(&root).is_empty(), "no key was changed on both sides");
            assert!(hidden_in(&root.join(".shale")).is_empty());
            assert!(!d.settings_dirty(), "the save is through");
        }
    }

    // spec: DATA-032, CFG-094
    #[test]
    fn data_032_two_foreign_versions_in_a_row_that_change_the_same_key_twice_do_not_make_a_value_of_the_first_count_as_ours() {
        use crate::vault::race_tests::{saves, their_moments};
        let (root, mut d) = vault_with("d32-twice", r#"{"version": 1, "bibliography": "old.bib", "print_font": "A"}"#);
        let file = VaultData::settings_path(&root);
        if !shale_fsio::exchange_supported(file.parent().unwrap()) {
            return;
        }
        d.settings.bibliography = "mine.bib".into();
        let (v1, v2) = (r#"{"version": 1, "bibliography": "t1.bib", "print_font": "A", "print_font_sans": "S1"}"#, r#"{"version": 1, "bibliography": "t2.bib", "print_font": "A", "print_font_sans": "S2"}"#);
        // the break: in `save_settings_try` build `ours` from `self.settings` that the first merge replaced (set `self.settings = merged_settings` before the write): "S1" counts as ours and beats their newer "S2"
        let armed = their_moments(&file, &[saves(v1), saves(v2)], false, 0);
        d.save_settings().unwrap();
        drop(armed);
        let v = on_disk(&root);
        assert_eq!((&v["bibliography"], &v["print_font_sans"]), (&Value::from("mine.bib"), &Value::from("S2")), "ours where both changed, their newer value where only they did: {v}");
        assert_eq!(settings_copies(&root), [v1.to_string(), v2.to_string()], "every foreign version that lost a key is kept");
        assert_eq!(d.notices.len(), 2, "one notice for each copy, told after the write went through: {:?}", d.notices);
        assert!(d.notices.iter().all(|n| n.contains("bibliography") && n.contains(".conflict-")), "{:?}", d.notices);
    }

    // spec: DATA-032, CFG-094
    #[test]
    fn data_032_settings_that_are_saved_at_every_try_are_an_error_the_change_stays_in_memory_and_the_next_save_writes_it() {
        use crate::vault::race_tests::{saves, their_moments, Theirs};
        let (root, mut d) = vault_with("d32-tries", r#"{"version": 1, "bibliography": "old.bib"}"#);
        let file = VaultData::settings_path(&root);
        if !shale_fsio::exchange_supported(file.parent().unwrap()) {
            return;
        }
        d.settings.bibliography = "mine.bib".into();
        let theirs: Vec<Theirs> = (0..crate::vault::NOTE_TRIES).map(|i| saves(&format!(r#"{{"version": 1, "bibliography": "old.bib", "print_font_sans": "S{i}"}}"#))).collect();
        // the break: in `save_settings_inner` read `for _ in 0..1`, or end the function with `Ok(SettingsSave::Unchanged)` after the loop
        let armed = their_moments(&file, &theirs, false, 0);
        let e = d.save_settings().unwrap_err();
        drop(armed);
        assert!(e.contains("again and again") && e.contains("nothing was written"), "{e}");
        assert_eq!(d.settings.bibliography, "mine.bib", "the change stays in memory");
        assert!(d.settings_dirty() && d.notices.is_empty());
        assert_eq!(on_disk(&root)["print_font_sans"], format!("S{}", crate::vault::NOTE_TRIES - 1).as_str());
        d.save_settings().unwrap();
        let v = on_disk(&root);
        assert_eq!((&v["bibliography"], &v["print_font_sans"]), (&Value::from("mine.bib"), &Value::from(format!("S{}", crate::vault::NOTE_TRIES - 1))));
    }

    // spec: CFG-094
    #[test]
    fn cfg_094_a_key_changed_on_both_sides_takes_ours_and_keeps_the_other_version_as_a_copy_that_is_told() {
        let theirs = br#"{"version": 1, "bibliography": "theirs.bib"}"#;
        let (root, mut d) = vault_with("clash", r#"{"version": 1, "bibliography": "old.bib"}"#);
        crate::fsutil::write_atomic(&VaultData::settings_path(&root), theirs).unwrap();
        d.settings.bibliography = "mine.bib".into();
        d.save_settings().unwrap();
        assert_eq!(on_disk(&root)["bibliography"], "mine.bib");
        let copies: Vec<_> = std::fs::read_dir(root.join(".shale")).unwrap().map(|e| e.unwrap().path()).filter(|p| p.file_name().unwrap().to_string_lossy().starts_with("settings.json.conflict-")).collect();
        assert_eq!(copies.len(), 1, "{copies:?}");
        assert_eq!(std::fs::read(&copies[0]).unwrap(), theirs.to_vec());
        assert_eq!(d.notices.len(), 1);
        assert!(d.notices[0].contains("bibliography") && d.notices[0].contains("settings.json.conflict-"), "{:?}", d.notices);
    }

    // spec: CFG-097, CFG-094
    #[test]
    fn cfg_097_a_clash_whose_write_fails_several_times_leaves_one_copy_and_the_notice_comes_once_when_a_save_goes_through() {
        use shale_fsio::fault::{self, Fault, Step};
        let theirs = r#"{"version": 1, "bibliography": "theirs.bib"}"#;
        let (root, mut d) = vault_with("copy-once", r#"{"version": 1, "bibliography": "old.bib"}"#);
        let file = VaultData::settings_path(&root);
        if !shale_fsio::exchange_supported(file.parent().unwrap()) {
            return;
        }
        crate::fsutil::write_atomic(&file, theirs.as_bytes()).unwrap();
        d.settings.bibliography = "mine.bib".into();
        let mut told = Vec::new();
        for _ in 0..3 {
            // the exchange is the step of the replace only, the copy is made without one
            let armed = fault::arm(Step::Exchange, 0, Fault::Error);
            told.push(d.save_settings().unwrap_err());
            drop(armed);
            // the break: in `save_settings_try` call `aside_name` and `create_new` as before instead of `keep_copy` (or delete the `find_copy` look at the start of `keep_copy`): one more copy at each try
            assert_eq!(settings_copies(&root), [theirs.to_string()], "one copy for the one version of the other file, however often the write fails");
            assert!(d.notices.is_empty(), "the notice comes when a save goes through");
        }
        assert!(told.iter().all(|t| *t == told[0]), "the same text each time, so the window tells it once: {told:?}");
        d.save_settings().unwrap();
        assert_eq!(on_disk(&root)["bibliography"], "mine.bib");
        assert_eq!(settings_copies(&root), [theirs.to_string()]);
        assert_eq!(d.notices.len(), 1, "{:?}", d.notices);
        assert!(d.notices[0].contains("settings.json.conflict-"), "{:?}", d.notices);
    }

    // spec: CFG-097, CFG-094
    #[test]
    fn cfg_097_a_second_and_different_version_of_the_other_file_gets_its_own_copy() {
        use shale_fsio::fault::{self, Fault, Step};
        let (t1, t2) = (r#"{"version": 1, "bibliography": "theirs1.bib"}"#, r#"{"version": 1, "bibliography": "theirs2.bib"}"#);
        let (root, mut d) = vault_with("copy-two", r#"{"version": 1, "bibliography": "old.bib"}"#);
        let file = VaultData::settings_path(&root);
        if !shale_fsio::exchange_supported(file.parent().unwrap()) {
            return;
        }
        d.settings.bibliography = "mine.bib".into();
        for theirs in [t1, t2] {
            crate::fsutil::write_atomic(&file, theirs.as_bytes()).unwrap();
            let armed = fault::arm(Step::Exchange, 0, Fault::Error);
            assert!(d.save_settings().is_err());
            drop(armed);
        }
        // the break: in `find_copy` delete the `crate::fsutil::read(p).is_ok_and(|b| b == bytes)` filter (any copy of the same length is taken for the copy: the second version is lost)
        let mut want = [t1.to_string(), t2.to_string()];
        want.sort();
        assert_eq!(settings_copies(&root), want, "each version of the other file is kept once");
    }

    // spec: CFG-097
    #[test]
    fn cfg_097_keep_copy_uses_a_copy_of_the_same_bytes_and_ignores_what_is_no_regular_file_of_those_bytes() {
        let dir = tmp("keep-copy");
        let file = dir.join("settings.json");
        std::fs::write(&file, b"current").unwrap();
        // a folder of that name, a file of the same length with other bytes, and a file of other length
        std::fs::create_dir(dir.join("settings.json.conflict-0-dir")).unwrap();
        std::fs::write(dir.join("settings.json.conflict-1-other"), b"theirX0").unwrap();
        std::fs::write(dir.join("settings.json.conflict-2-short"), b"the").unwrap();
        let first = keep_copy(&file, b"theirs0", false).unwrap();
        assert_eq!(std::fs::read(&first).unwrap(), b"theirs0");
        assert!(first.file_name().unwrap().to_string_lossy().starts_with("settings.json.conflict-"));
        // the break: in `keep_copy` delete the early `return Ok(found)` (a second copy is made)
        assert_eq!(keep_copy(&file, b"theirs0", false).unwrap(), first, "found again, none made");
        assert_eq!(keep_copy(&file, b"theirs0", true).unwrap(), first, "also for a private one: it is the same version");
        let count = |d: &Path| std::fs::read_dir(d).unwrap().count();
        assert_eq!(count(&dir), 5, "the file, three other entries, the copy and no more");
        let second = keep_copy(&file, b"theirs1", false).unwrap();
        assert_ne!(second, first, "other bytes, own copy");
        assert_eq!(std::fs::read(&second).unwrap(), b"theirs1");
        // a file that names the copy of another file is not a candidate
        std::fs::write(dir.join("other.json.conflict-9"), b"theirs2").unwrap();
        let third = keep_copy(&file, b"theirs2", false).unwrap();
        assert_eq!(std::fs::read(&third).unwrap(), b"theirs2");
        assert!(third.file_name().unwrap().to_string_lossy().starts_with("settings.json.conflict-"));
    }

    // spec: CFG-097
    #[cfg(unix)]
    #[test]
    fn cfg_097_keep_copy_does_not_take_a_link_for_the_copy_and_a_private_copy_is_owner_only() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tmp("keep-copy-link");
        let file = dir.join("settings.json");
        let elsewhere = tmp("keep-copy-link-target");
        std::fs::write(elsewhere.join("t"), b"theirs").unwrap();
        std::os::unix::fs::symlink(elsewhere.join("t"), dir.join("settings.json.conflict-0-link")).unwrap();
        // the break: in `find_copy` read the candidate with `std::fs::metadata` instead of `symlink_metadata` (a link to a file of the same bytes is taken)
        let copy = keep_copy(&file, b"theirs", true).unwrap();
        assert!(std::fs::symlink_metadata(&copy).unwrap().file_type().is_file(), "a file of its own, not the link");
        assert_ne!(copy, dir.join("settings.json.conflict-0-link"));
        // the break: in `keep_copy` call `create_new` also when `private` is set
        assert_eq!(std::fs::metadata(&copy).unwrap().permissions().mode() & 0o777, 0o600);
    }

    // spec: CFG-094, CFG-097
    #[test]
    fn cfg_094_a_list_changed_on_both_sides_is_one_value_and_takes_ours_as_before() {
        // the lists of entries with an identity are merged entry by entry for `config.toml` only (`config/merge.rs`, CFG-097): `merge_value` and the vault settings stay as they were
        let (base, ours, theirs) = (serde_json::json!({"a": [1]}), serde_json::json!({"a": [2]}), serde_json::json!({"a": [3]}));
        let mut clash = Vec::new();
        // the break: in `merge_value` handle `(Value::Array, Value::Array)` entry by entry
        let merged = merge_value("", Some(&base), Some(&ours), Some(&theirs), &mut clash).unwrap();
        assert_eq!((merged, clash), (serde_json::json!({"a": [2]}), vec!["a".to_string()]));
    }

    // spec: CFG-094
    #[test]
    fn cfg_094_a_file_of_a_newer_shale_with_a_field_of_another_type_is_never_renamed_or_replaced() {
        let original = r#"{"version": 99, "sync": 5, "people_dir": "Kontakte"}"#;
        let (root, mut d) = vault_with("newer-type", original);
        let p = VaultData::settings_path(&root);
        assert!(!d.settings_writable());
        d.settings.people_dir = "x".into();
        d.save().unwrap();
        assert_eq!(std::fs::read(&p).unwrap(), original.as_bytes());
        assert!(!std::fs::read_dir(root.join(".shale")).unwrap().any(|e| e.unwrap().file_name().to_string_lossy().contains(".broken-")), "undo the fix: remove the `is_newer` arm of `load_with`");
        // a file that turns newer while the window runs is not written either, and the change stays in memory
        let (root, mut d) = vault_with("newer-later", r#"{"version": 1}"#);
        let p = VaultData::settings_path(&root);
        crate::fsutil::write_atomic(&p, br#"{"version": 99, "sync": 5}"#).unwrap();
        d.settings.bibliography = "mine.bib".into();
        assert!(d.save_settings().unwrap_err().contains("newer"));
        assert_eq!(std::fs::read(&p).unwrap(), br#"{"version": 99, "sync": 5}"#.to_vec());
        assert!(d.settings_dirty(), "the change is kept");
    }

    // spec: CFG-094
    #[test]
    fn cfg_094_while_the_vault_is_busy_the_change_stays_and_is_written_when_it_is_free() {
        let (root, mut d) = vault_with("busy", r#"{"version": 1}"#);
        let tree = crate::git::TreeLock::default();
        d.settings.bibliography = "mine.bib".into();
        let held = tree.try_hold().unwrap();
        assert_eq!(d.save_settings_unless_busy(&tree).unwrap(), SettingsSave::Busy);
        assert!(on_disk(&root).get("bibliography").is_none());
        assert!(d.settings_dirty(), "never dropped");
        drop(held);
        assert_eq!(d.save_settings_unless_busy(&tree).unwrap(), SettingsSave::Written);
        assert_eq!(on_disk(&root)["bibliography"], "mine.bib");
        assert!(!d.settings_dirty());
        assert_eq!(d.save_settings_unless_busy(&tree).unwrap(), SettingsSave::Unchanged);
    }

    // spec: CFG-094
    #[test]
    fn cfg_094_the_state_is_saved_alone_and_leaves_the_settings_file_as_it_is() {
        let (root, mut d) = vault_with("state-only", r#"{"version": 1, "bibliography": "a.bib"}"#);
        crate::fsutil::write_atomic(&VaultData::settings_path(&root), br#"{"version": 1, "bibliography": "b.bib"}"#).unwrap();
        d.settings.bibliography = "c.bib".into();
        d.state.tabs = vec![file_tab("a.md", false)];
        d.save_state_checked(&NothingPrivate).unwrap();
        assert_eq!(on_disk(&root)["bibliography"], "b.bib");
        assert!(crate::fsutil::read(VaultData::state_path(&root)).unwrap().len() > 2);
    }

    // spec: CFG-094
    #[test]
    fn cfg_094_a_save_holds_the_vaults_tree_lock_and_while_a_sync_holds_it_the_change_stays_for_the_tick() {
        let (root, mut d) = vault_with("save-tree", r#"{"version": 1}"#);
        let tree = crate::git::TreeLock::default();
        d.tree = TreeHandle(Some(tree.clone()));
        d.settings.bibliography = "mine.bib".into();
        let held = tree.try_hold().unwrap();
        // the line that undoes the fix: write in `save_settings` without taking `self.tree`
        assert!(d.save_settings().unwrap_err().contains("saved when the sync has finished"));
        assert!(on_disk(&root).get("bibliography").is_none() && d.settings_dirty());
        drop(held);
        // the tick writes it, and a save writes (and gives the lock back)
        assert_eq!(d.save_settings_unless_busy(&tree).unwrap(), SettingsSave::Written);
        d.settings.print_font = "A".into();
        d.save_settings().unwrap();
        assert_eq!(on_disk(&root)["print_font"], "A");
        assert!(tree.try_hold().is_some(), "the lock is free again");
    }

    // spec: CFG-094
    #[test]
    fn cfg_094_two_add_ons_or_two_keys_of_one_table_changed_on_different_sides_are_merged_and_no_copy_is_made() {
        let base = r#"{"version": 1, "addons": {"zammad": {"a": 1, "b": 1}, "paperless": {"x": 1}}}"#;
        let (root, mut d) = vault_with("merge-addons", base);
        // the file: another device changed the add-on paperless and the key b of zammad
        crate::fsutil::write_atomic(&VaultData::settings_path(&root), br#"{"version": 1, "addons": {"zammad": {"a": 1, "b": 2}, "paperless": {"x": 5}}}"#).unwrap();
        // here: the key a of zammad, and a new add-on
        d.settings.other.insert("addons".into(), serde_json::json!({"zammad": {"a": 9, "b": 1}, "paperless": {"x": 1}, "caldav": {"k": 1}}));
        d.save_settings().unwrap();
        // the line that undoes the fix: take the whole value of a top-level key from one side, as the first version did
        assert_eq!(on_disk(&root)["addons"], serde_json::json!({"zammad": {"a": 9, "b": 2}, "paperless": {"x": 5}, "caldav": {"k": 1}}));
        assert!(d.notices.is_empty());
        assert!(!std::fs::read_dir(root.join(".shale")).unwrap().any(|e| e.unwrap().file_name().to_string_lossy().contains(".conflict-")));
        // the same key changed on both sides is still a clash that names the key
        let (root, mut d) = vault_with("merge-addons-clash", base);
        crate::fsutil::write_atomic(&VaultData::settings_path(&root), br#"{"version": 1, "addons": {"zammad": {"a": 2, "b": 1}, "paperless": {"x": 1}}}"#).unwrap();
        d.settings.other.insert("addons".into(), serde_json::json!({"zammad": {"a": 9, "b": 1}, "paperless": {"x": 1}}));
        d.save_settings().unwrap();
        assert_eq!(on_disk(&root)["addons"]["zammad"]["a"], 9);
        assert!(d.notices[0].contains("addons.zammad.a"), "{:?}", d.notices);
    }

    // spec: CFG-094
    #[test]
    fn cfg_094_at_exit_a_busy_lock_is_waited_for_and_when_it_stays_busy_the_change_is_kept_and_merged_at_the_next_start() {
        let (root, mut d) = vault_with("exit", r#"{"version": 1, "bibliography": "old.bib", "print_font": "A"}"#);
        let rescue = tmp("exit-rescue");
        let tree = crate::git::TreeLock::default();
        d.tree = TreeHandle(Some(tree.clone()));
        d.settings.bibliography = "mine.bib".into();
        let held = tree.try_hold().unwrap();
        let short = std::time::Duration::from_millis(20);
        let err = d.save_settings_final(&rescue, short).unwrap_err();
        // the line that undoes the fix: let the final save give up without `rescue_settings`
        assert!(err.contains("kept in") && err.contains("merged at the next start"), "{err}");
        assert_eq!(on_disk(&root)["bibliography"], "old.bib", "the file was not written behind the sync");
        drop(held);
        drop(d);
        // meanwhile the sync brought another device's change of another key
        crate::fsutil::write_atomic(&VaultData::settings_path(&root), br#"{"version": 1, "bibliography": "old.bib", "print_font": "B"}"#).unwrap();
        // the next start takes the kept change over and the first save merges it three ways
        let (mut again, _) = VaultData::load(&root);
        assert!(again.take_rescued(&rescue).is_some());
        assert!(again.settings_dirty());
        again.save_settings().unwrap();
        let v = on_disk(&root);
        assert_eq!((&v["bibliography"], &v["print_font"]), (&Value::from("mine.bib"), &Value::from("B")), "{v}");
        assert!(std::fs::read_dir(&*rescue).unwrap().next().is_none(), "the kept file is removed once saved");
        // a free lock: the final save just writes
        let (root, mut d) = vault_with("exit-free", r#"{"version": 1}"#);
        d.tree = TreeHandle(Some(crate::git::TreeLock::default()));
        d.settings.bibliography = "x.bib".into();
        d.save_settings_final(&rescue, short).unwrap();
        assert_eq!(on_disk(&root)["bibliography"], "x.bib");
    }

    // spec: CFG-094
    #[test]
    fn cfg_094_a_kept_file_that_cannot_be_used_is_told_and_moved_aside_and_a_later_rescue_does_not_write_over_it() {
        let (root, mut d) = vault_with("rescue-bad", r#"{"version": 1}"#);
        let dir = tmp("rescue-bad-dir");
        let kept = rescue_file(&dir, &root);
        assert!(d.take_rescued(&dir).is_none(), "no file: nothing to say");
        for (n, bad) in [&b"{ not json"[..], br#"{"vault": "elsewhere", "base": {}, "ours": {}}"#, br#"{"vault": "V", "base": {}}"#].into_iter().enumerate() {
            let text = String::from_utf8_lossy(bad).replace("\"V\"", &format!("{:?}", root.to_string_lossy()));
            crate::fsutil::write_atomic(&kept, text.as_bytes()).unwrap();
            let said = d.take_rescued(&dir).unwrap_or_else(|| panic!("case {n} is silent"));
            assert!(said.contains("could not be used") && said.contains(".unusable-"), "{said}");
            assert!(!kept.exists(), "moved away from the name a rescue writes to");
        }
        let aside: Vec<_> = std::fs::read_dir(&*dir).unwrap().map(|e| e.unwrap().path()).collect();
        assert_eq!(aside.len(), 3, "each one is kept: {aside:?}");
        // a file that is there and was not taken over is never written over by a rescue
        crate::fsutil::write_atomic(&kept, b"{ still not used").unwrap();
        d.settings.bibliography = "mine.bib".into();
        let made = d.rescue_settings(&dir).unwrap();
        assert_ne!(made, kept);
        assert_eq!(std::fs::read(&kept).unwrap(), b"{ still not used");
    }

    // spec: CFG-094
    #[test]
    fn cfg_094_a_kept_file_is_removed_by_the_next_save_that_goes_through_and_a_repeated_rescue_replaces_its_own_file() {
        let (root, mut d) = vault_with("rescue-remembered", r#"{"version": 1}"#);
        let dir = tmp("rescue-remembered-dir");
        let tree = crate::git::TreeLock::default();
        d.tree = TreeHandle(Some(tree.clone()));
        d.settings.bibliography = "mine.bib".into();
        let held = tree.try_hold().unwrap();
        let short = std::time::Duration::from_millis(20);
        assert!(d.save_settings_final(&dir, short).is_err());
        // the line that undoes the fix: do not remember the file in `rescue_settings`
        // a second rescue of the same state (the vault is switched) leaves one file
        d.settings.print_font = "A".into();
        let again = d.rescue_settings(&dir).unwrap();
        assert_eq!(std::fs::read_dir(&*dir).unwrap().count(), 1, "one kept file: {again:?}");
        drop(held);
        // the normal save goes through: the kept file is gone, and a new load changes nothing
        d.save_settings().unwrap();
        assert_eq!(std::fs::read_dir(&*dir).unwrap().count(), 0);
        let (mut next, _) = VaultData::load(&root);
        assert!(next.take_rescued(&dir).is_none());
        assert_eq!((next.settings.bibliography.as_str(), next.settings.print_font.as_str()), ("mine.bib", "A"));
        assert!(!next.settings_dirty());
    }

    // spec: CFG-094
    #[test]
    fn cfg_094_a_file_kept_under_another_name_is_told_with_its_path_at_the_next_start() {
        let (root, mut d) = vault_with("rescue-newer", r#"{"version": 1}"#);
        let dir = tmp("rescue-newer-dir");
        let plain = rescue_file(&dir, &root);
        std::fs::create_dir_all(&*dir).unwrap();
        let newer = aside_name(&plain, "newer");
        crate::fsutil::write_atomic(&newer, b"{}").unwrap();
        let said = d.take_rescued(&dir).expect("told");
        assert!(said.contains(&newer.display().to_string()), "{said}");
    }
}
