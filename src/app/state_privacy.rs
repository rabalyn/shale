//! What of the session state is private (SYNC-231): the window answers it from the open vault, by the rules of the sync's check
//! (`git::guard`), so nothing is read from the disk and the vault is not opened again at a save (#1665).

use super::ShaleApp;
use crate::git::{guard, own_server};
use crate::personal_data::{Known, KnownSource};
use crate::vault::{rel_to_string, Vault};
use crate::vault_state::{Privacy, VaultSettings};
use std::path::Path;
use std::sync::Arc;

/// The known contacts of the open vault, kept from one save of the state to the next.
#[derive(Default)]
pub(crate) struct StatePrivacy {
    /// the vault and its generation at the last look
    seen: Option<(u64, u64)>,
    books: Vec<String>,
    /// what the contact notes were, as a number
    print: u64,
    known: Option<Arc<Known>>,
    /// how often the list was built
    #[cfg(test)]
    pub(crate) builds: u32,
}

/// Whether the note at `rel` gives names to the list of contacts (SITE-100).
fn is_contact(vault: &Vault, books: &[String], rel: &Path) -> bool {
    let path = rel_to_string(rel);
    path.to_ascii_lowercase().ends_with(".md") && (books.iter().any(|b| crate::personal_data::below(&path, b)) || vault.kept_type(rel).and_then(crate::note_types::known::get).is_some_and(|k| k.graph == Some(crate::note_types::PERSON)))
}

/// A number that changes when a contact note comes, goes or changes.
fn contacts_print(vault: &Vault, books: &[String]) -> u64 {
    vault
        .notes
        .iter()
        .filter(|(p, _)| !vault.is_shadow_copy(p) && is_contact(vault, books, p))
        .map(|(p, n)| crate::digest::fnv(&format!("{}\n{:?}\n{}\n{}\n{}", p.display(), n.mtime, n.synced, n.text.len(), n.unreadable.is_some())))
        .fold(vault.uid, u64::wrapping_add)
}

impl StatePrivacy {
    /// The list of contacts: built again only when a contact note changed. Only the contact notes are read for it.
    fn known(&mut self, vault: &Vault, settings: &VaultSettings) -> Arc<Known> {
        let books = settings.book_folders();
        let now = Some((vault.uid, vault.generation));
        if let Some(known) = self.known.as_ref().filter(|_| self.seen == now && self.books == books) {
            return Arc::clone(known);
        }
        let print = contacts_print(vault, &books);
        let same = print == self.print && books == self.books;
        (self.seen, self.print) = (now, print);
        if let Some(known) = self.known.as_ref().filter(|_| same) {
            return Arc::clone(known);
        }
        #[cfg(test)]
        {
            self.builds += 1;
        }
        let known = Arc::new(KnownSource::of_vault(vault, settings).only(|p| is_contact(vault, &books, p)).read());
        self.books = books;
        self.known = Some(Arc::clone(&known));
        known
    }
}

/// The check of one save.
struct Rule<'a> {
    vault: &'a Vault,
    folders: Vec<String>,
    addons: String,
    known: Arc<Known>,
}

impl Privacy for Rule<'_> {
    fn file(&self, path: &str) -> bool {
        if self.folders.iter().any(|f| guard::in_folder(path, f)) {
            return true;
        }
        if !path.to_ascii_lowercase().ends_with(".md") {
            return false;
        }
        let rel = Path::new(path);
        match self.vault.notes.get(rel) {
            Some(n) => n.unreadable.is_some() || guard::held_type(self.vault.kept_type(rel).map(str::to_string), path, &self.addons).is_some(),
            // a note the index does not hold: its type is not known
            None => !self.vault.drawings.contains_key(rel),
        }
    }

    fn text(&self, text: &str) -> bool {
        guard::text_finding(".shale/state.json", text.to_string(), &self.known).is_some()
    }

    fn addons(&self) -> bool {
        true
    }

    fn holds(&self, path: &str) -> bool {
        self.vault.file(Path::new(path)).is_some()
    }
}

impl ShaleApp {
    /// Write the session state of the open vault: what the sync would hold back stays on this device (SYNC-230). Without an open
    /// vault to judge by, `state.json` is left as it is (SYNC-232).
    pub(crate) fn save_vault_state(&mut self) -> Result<(), String> {
        let folders = self.ignore_sources().folders();
        let Some(vault) = self.vault.as_ref().filter(|v| v.root == self.vdata.root) else {
            return self.vdata.save_state();
        };
        let root = vault.root.clone();
        // SYNC-241: with "this server is mine" nothing is left out
        if own_server::is_on(&root) {
            return self.vdata.save_state_whole();
        }
        let known = self.sync.privacy.known(vault, &self.vdata.settings);
        let addons = crate::addons::path::check_addons_name(&self.vdata.settings.addons_folder).map(|p| rel_to_string(p.as_path())).unwrap_or_default();
        self.vdata.save_state_checked(&Rule { vault, folders, addons, known })?;
        // SYNC-243: the file is the filtered one again, so the sync may take it
        if self.vdata.state_can_be_written() {
            own_server::resaved(&root)?;
        }
        Ok(())
    }

    /// The vault changed since the state was judged: what is private may have changed with it.
    pub(crate) fn state_privacy_moved(&self) -> bool {
        self.vault.as_ref().is_some_and(|v| self.sync.privacy.seen != Some((v.uid, v.generation)))
    }
}
