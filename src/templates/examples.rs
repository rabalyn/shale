//! The example templates (TPL-071 to TPL-074, #1206): what a new vault starts with so that a person sees how templates, capture
//! and folder rules fit together, and what "Add the example templates" adds to a vault that is there already.
//!
//! The files are written once and are the person's own from then on: nothing here writes an existing file, and nothing reads them back
//! except the ordinary template list. The folders and the file names are always English, whatever the language of the window (they are
//! paths); what is inside the files is in `example_texts`. A vault with the older `Examples/` folder keeps its own templates: an example
//! whose namesake is there is not written again.

pub use super::example_texts::files;
use super::example_texts::{BOOK, DAILY, INBOX, MEETINGS, WEEKLY};
use super::model::{CAPTURE_DIR, DROP_IN_DIR, NEW_NOTES_DIR, NOTES_DIR};
use super::rules;
use crate::git::{TreeGuard, TreeLock};
use crate::i18n::tr;
use crate::vault_state::{self, AddressBook, BookKind, FolderRule, VaultData, VaultSettings};
use std::io;
use std::path::{Path, PathBuf};

/// The group of the first examples (#1206), which vaults made before #1617 have.
const OLD_DIR: &str = "Examples";

/// The folders of the examples, vault-relative with `/` (TPL-071), and the folders of the template files last.
pub fn folders() -> Vec<String> {
    let mut all: Vec<String> = [BOOK, MEETINGS, DAILY, WEEKLY, INBOX].iter().map(|f| f.to_string()).collect();
    all.extend([NEW_NOTES_DIR, DROP_IN_DIR, CAPTURE_DIR].iter().map(|d| format!("{NOTES_DIR}/{d}")));
    all
}

/// The one address book of a new vault, written explicitly (TPL-071, TPL-074).
pub fn address_book() -> AddressBook {
    AddressBook { name: BOOK.to_string(), folder: BOOK.to_string(), kind: BookKind::Own, ..Default::default() }
}

/// The folder rules of the examples (TPL-071): each names the template of the vault at `root`, which is the older one when only that is there.
pub fn folder_rules(root: &Path) -> Vec<FolderRule> {
    let there = |dir: &str, name: &str| under(root, &format!("{NOTES_DIR}/{dir}/{name}.md")).exists();
    let rule = |folder: &str, name: &str| {
        let dir = if !there(NEW_NOTES_DIR, name) && there(OLD_DIR, name) { OLD_DIR } else { NEW_NOTES_DIR };
        FolderRule { folder: folder.to_string(), template: format!("{dir}/{name}") }
    };
    vec![rule(BOOK, "Person"), rule(MEETINGS, "Meeting"), rule(DAILY, "Daily"), rule(WEEKLY, "Weekly")]
}

/// `rel` (with `/`) below `root`, joined part by part.
fn under(root: &Path, rel: &str) -> PathBuf {
    rel.split('/').fold(root.to_path_buf(), |p, part| p.join(part))
}

/// Add the rules of the examples for the folders that have no rule yet (TPL-073): a folder with a rule keeps it. How many were added.
pub fn add_rules(root: &Path, settings: &mut VaultSettings) -> usize {
    let mut added = 0;
    for rule in folder_rules(root) {
        let at = rules::normalize(&rule.folder);
        if settings.templates.folder_rules.iter().all(|r| rules::normalize(&r.folder) != at) {
            settings.templates.folder_rules.push(rule);
            added += 1;
        }
    }
    added
}

/// Add the `Addressbook` book after the books the vault has, unless a book has that folder already (TPL-073). Nothing that is there
/// changes, and the first own book stays the folder where new contacts are made. Whether it was added.
pub fn add_book(settings: &mut VaultSettings) -> bool {
    let book = address_book();
    let same = |f: &str| f.trim().trim_matches('/').eq_ignore_ascii_case(&book.folder);
    let mut list = settings.books();
    if list.iter().any(|b| same(&b.folder)) {
        return false;
    }
    list.push(book);
    settings.address_books = list;
    settings.sync_people_dir();
    true
}

/// What "Add the example templates" did.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Added {
    /// the template files written
    pub files: usize,
    /// the template files that were there and were left alone
    pub skipped: usize,
    pub rules: usize,
    pub book: bool,
}

/// Write the example files below `templates/notes/` of the vault at `root`; a file that exists is skipped and never changed, and so is
/// one whose namesake is in the older folder `Examples/` (TPL-073).
/// Returns (written, skipped).
pub fn write_files(tree: &TreeGuard, root: &Path) -> io::Result<(usize, usize)> {
    tree.covers(root)?;
    let (mut written, mut skipped) = (0, 0);
    for f in files() {
        let name = f.id.rsplit('/').next().unwrap_or_default();
        if under(root, &format!("{NOTES_DIR}/{OLD_DIR}/{name}.md")).exists() {
            skipped += 1;
            continue;
        }
        let path = under(root, &format!("{NOTES_DIR}/{}.md", f.id));
        crate::vault::write_path(root, &path)?;
        if let Some(dir) = path.parent() {
            crate::fsutil::make_dirs_in(root, dir)?;
        }
        match crate::fsutil::create_new(&path, f.text.as_bytes()) {
            Ok(()) => written += 1,
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => skipped += 1,
            Err(e) => return Err(e),
        }
    }
    Ok((written, skipped))
}

/// "Add the example templates" in a vault that is there (TPL-073): the files, and with `with_rules` and `with_book` the rules and the
/// book, in `settings` (the caller saves them). Nothing is overwritten and no existing rule or book is changed.
pub fn add_to_vault(tree: &TreeGuard, root: &Path, settings: &mut VaultSettings, with_rules: bool, with_book: bool) -> io::Result<Added> {
    let (files, skipped) = write_files(tree, root)?;
    let mut added = Added { files, skipped, ..Added::default() };
    if with_rules || with_book {
        for f in folders().iter().filter(|f| !f.starts_with(NOTES_DIR)) {
            let folder = under(root, f);
            crate::vault::write_path(root, &folder)?;
            crate::fsutil::make_dirs_in(root, &folder)?;
        }
    }
    if with_rules {
        added.rules = add_rules(root, settings);
    }
    if with_book {
        added.book = add_book(settings);
    }
    Ok(added)
}

/// Make the folders, the files and the settings of a vault that Shale has just created at `root` (TPL-071): an empty folder or one
/// that did not exist. The caller never calls this for a vault that is there.
pub fn create(root: &Path) -> io::Result<()> {
    for f in folders() {
        std::fs::create_dir_all(under(root, &f))?;
    }
    // held until the settings are written too
    let lock = TreeLock::for_vault(root);
    let tree = lock.try_hold().ok_or_else(|| io::Error::other(tr("templates-tree-busy")))?;
    write_files(&tree, root)?;
    let path = VaultData::settings_path(root);
    let loaded = vault_state::load_held::<VaultSettings>(&tree, &path);
    let mut settings = loaded.value;
    if settings.address_books.is_empty() {
        settings.address_books.push(address_book());
        settings.sync_people_dir();
    } else {
        add_book(&mut settings);
    }
    add_rules(root, &mut settings);
    vault_state::save(&path, &settings, loaded.writable).map(|_| ())
}
