//! A note made in the home folder of a sink is marked for it (XWIKI-148, #1194; PAL-026): for every sink that is switched on in the vault, has a
//! note property (`note_property`, EXT-134) and a `home` setting below the top of the vault, a Markdown note made in that folder, or in a folder
//! below it, gets the property `true` in its front matter at once; a note moved into the home from outside gets it `false` when it has no such
//! key (the person ticks it when the note should go). The core names no sink: the sinks that are known come from the manifests of the add-ons
//! that are switched on ([`set_known`], refreshed by the window), the home from the vault's settings file.

use super::homes as folders;
use super::settings;
use crate::git::TreeGuard;
use crate::vault_state::{self, VaultData, VaultSettings};
use crate::{fsutil, markdown, note_create, note_props};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, Once};

/// A sink that marks its notes with a property.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Known {
    pub addon: String,
    pub sink: String,
    /// the property of its manifest (`note_property`)
    pub property: String,
    /// the manifest's `home_keys` (EXT-152): where the sink's home folders are in its settings; none is the plain key `home`
    pub home_keys: Option<String>,
}

static KNOWN: Mutex<Vec<Known>> = Mutex::new(Vec::new());

/// Tell which sinks there are now (the ones of the add-ons that are switched on); a change replaces the list.
pub fn set_known(list: Vec<Known>) {
    let mut known = KNOWN.lock().unwrap_or_else(|e| e.into_inner());
    if *known != list {
        *known = list;
    }
}

/// The sinks that are known now.
pub fn known() -> Vec<Known> {
    KNOWN.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// The note properties of the sinks that are known now, each once: the keys that no template of an add-on may set (TPL-062).
pub fn properties() -> Vec<String> {
    let mut all: Vec<String> = known().into_iter().map(|k| k.property).collect();
    all.sort();
    all.dedup();
    all
}

/// The `(property, home)` of every home of every known sink that is switched on in `settings`, a sink with several homes once for each (EXT-152,
/// XWIKI-160). A sink with no home, or one whose home is the top of the vault, has none here (with the home at the top every note would be
/// published, so nothing is added).
pub fn homes(settings: &VaultSettings, known: &[Known]) -> Vec<(String, PathBuf)> {
    known
        .iter()
        .flat_map(|k| {
            let mine = settings::read(settings, &k.addon, &k.sink);
            let list = if mine.enabled { folders::homes_of(k.home_keys.as_deref().unwrap_or(folders::DEFAULT_KEY), &mine.values) } else { Vec::new() };
            let whole_vault = list.iter().any(|h| h.as_os_str().is_empty());
            let list = if whole_vault { Vec::new() } else { list };
            list.into_iter().map(|h| (k.property.clone(), h))
        })
        .collect()
}

/// Has the front matter of `text` the key `key`?
pub fn has_key(text: &str, key: &str) -> bool {
    markdown::front_matter_values(text).iter().any(|(k, _)| k.eq_ignore_ascii_case(key))
}

/// `text` of the new note `rel`, with the property of every home that holds it set `true`, unless the note has the key already (a template's
/// `false` wins).
pub fn with_properties(rel: &Path, text: &str, homes: &[(String, PathBuf)]) -> String {
    let mut out = text.to_string();
    for (property, home) in homes {
        if rel.starts_with(home) && !has_key(&out, property) {
            out = note_props::set_property(&out, property, "true");
        }
    }
    out
}

/// The properties that a note moved from `from` to `to` gets, `false` each (the note has no such key yet is the caller's check): those of the
/// sinks whose homes `to` is in and `from` is in none of (a move from one home to another of the same sink changes nothing), each once.
pub fn moved_into(homes: &[(String, PathBuf)], from: &Path, to: &Path) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for (property, _) in homes {
        let mine = || homes.iter().filter(|(p, _)| p == property).map(|(_, h)| h);
        if !out.contains(property) && mine().any(|h| to.starts_with(h)) && !mine().any(|h| from.starts_with(h)) {
            out.push(property.clone());
        }
    }
    out
}

/// The settings of the vault at `root` as the file holds them now; an unreadable or newer file gives the defaults and is left alone.
pub fn settings_of(root: &Path) -> VaultSettings {
    let bytes = fsutil::read(VaultData::settings_path(root)).unwrap_or_default();
    vault_state::parse::<VaultSettings>(&bytes).map(|(s, _)| s).unwrap_or_default()
}

/// Register the hook of the new notes (once, at start): it marks a note made in the home of a sink.
pub fn register() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| note_create::on_created(after_create));
}

fn after_create(tree: &TreeGuard, root: &Path, _folder: &Path, file: &Path) -> io::Result<()> {
    let known = known();
    let Ok(rel) = file.strip_prefix(root) else { return Ok(()) };
    if known.is_empty() {
        return Ok(());
    }
    let homes = homes(&settings_of(root), &known);
    if !homes.iter().any(|(_, home)| rel.starts_with(home)) {
        return Ok(());
    }
    mark_note(tree, root, rel, file, &homes)
}

/// Give the new note `rel` (at `file`) the properties of the homes that hold it. The note is replaced only if it still holds the bytes that were read (`vault::replace_file_bytes`,
/// #1432): the hook runs after the file was made and before the caller has it, but another program may save it in that moment. Then its version stays, the note is read
/// again and the properties are set on the **new** text, at most `NOTE_TRIES` times in all, then it is an error. A note that is gone is left gone (nothing is made). An error
/// of the hook is logged and never removes the new note (`note_create::run_hooks`).
fn mark_note(tree: &TreeGuard, root: &Path, rel: &Path, file: &Path, homes: &[(String, PathBuf)]) -> io::Result<()> {
    for _ in 0..crate::vault::NOTE_TRIES {
        let bytes = match fsutil::read(file) {
            Ok(b) => b,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(e),
        };
        // read as a note: a byte order mark that a program put in front is no part of the text and stays in the file (#1479); the form is taken again at every read
        let (text, form) = crate::vault::decode_note(bytes.clone()).map_err(|why| io::Error::new(io::ErrorKind::InvalidData, format!("{}: {why}", file.display())))?;
        let new = with_properties(rel, &text, homes);
        if new == text {
            return Ok(());
        }
        // the properties of a sink are a rewrite by the host, no edit of the front matter of an import or an add-on's note (OWN-013)
        let new = crate::note_rules::rewritten(&text, &new);
        let out = crate::vault::encode_note(&new, form)?;
        match crate::vault::replace_file_bytes(tree, root, rel, &bytes, &out) {
            Ok(crate::vault::BytesWrite::Written) => return Ok(()),
            Ok(crate::vault::BytesWrite::Changed { .. }) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::other(format!("{} was changed by another program again and again; its properties were not set", file.display())))
}

/// The list of known sinks is one for the whole process: the tests that set it take turns.
#[cfg(test)]
pub(crate) static TEST_TURN: Mutex<()> = Mutex::new(());
