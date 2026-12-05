//! The address-book families of the started add-ons in the window (EXT-114, EXT-115): where the notes of such a family go (the folder of the
//! vault's book of its kind, once the vault has one), the book that the first note of a family adds to the vault, and the matching of the
//! family's contacts with the own address books, which runs after a run of the add-on and when an own note changes ([`crate::contacts::service`]).
//! [`AddonsApp`] owns the state; this file is its methods, so `mod.rs` stays what it was.

use super::AddonsApp;
use crate::chat::Waker;
use crate::contacts::service::{Candidate, Family, Tick};
use crate::extension::services::folders::chosen;
use crate::vault::Vault;
use crate::vault_state::{BookKind, VaultSettings};
use serde_json::{Map, Value};
use shale_source_protocol::NoteLayout;
use std::collections::HashMap;

/// The setting the folder of an address book is named by in a refusal (ADDON-006).
const SETTING: &str = "Address book folder";

/// The folders of the families of add-on `id` as typed (relative to the addons folder): the person's choice (`addons.<id>.folders.<family>`) and,
/// for a family that is an address book, **the folder of the vault's book of its kind** when the vault has one with a folder (EXT-114): the
/// person renames it in Settings → Vault and the next note goes there.
pub fn family_folders(addons: &Map<String, Value>, id: &str, families: &[NoteLayout], settings: &VaultSettings) -> HashMap<String, String> {
    let mut out = chosen(addons, id);
    let books = settings.address_books.iter();
    for layout in families {
        let Some(kind) = layout.address_book.as_ref().and_then(|b| BookKind::of_decl(&b.kind)) else { continue };
        if let Some(book) = books.clone().find(|b| b.kind == kind && !b.folder.trim().trim_matches('/').is_empty()) {
            out.insert(layout.family_name().to_string(), book.folder.trim().trim_matches('/').to_string());
        }
    }
    out
}

impl AddonsApp {
    /// The services of started add-on `id`, for a test that plays the add-on's requests.
    #[cfg(test)]
    pub(crate) fn services_of(&self, id: &str) -> Option<std::sync::Arc<super::services::Services>> {
        self.hosts.get(id).map(|r| std::sync::Arc::clone(&r.services))
    }

    /// The address-book families of started add-on `id` (EXT-114).
    fn address_books_of(&self, id: &str) -> Vec<NoteLayout> {
        self.hosts.get(id).map(|r| r.services.address_books()).unwrap_or_default()
    }

    /// The book that the note of `family` of add-on `id` adds to the vault (EXT-114): its kind, its default name and its folder (the person's
    /// choice for the family, else the manifest's); none when the family is no address book or declares no folder.
    pub fn book_of(&self, addons: &Map<String, Value>, id: &str, family: &str) -> Option<(BookKind, String, String)> {
        let layout = self.address_books_of(id).into_iter().find(|l| l.family_name() == family)?;
        let decl = layout.address_book.as_ref()?;
        let folder = chosen(addons, id).remove(family).filter(|f| !f.trim().is_empty()).or_else(|| layout.folder.clone())?;
        Some((BookKind::of_decl(&decl.kind)?, decl.name.clone(), folder.trim().trim_matches('/').to_string()))
    }

    /// Every frame: the matching of the contacts of the started add-ons with the own address books (EXT-115). The families are those of the
    /// started add-ons that declare an address book, at the folder of their book (checked on the resolved path, ADDON-006); `me` is this computer.
    pub fn match_contacts(&mut self, addons: &Map<String, Value>, vault: Option<&Vault>, settings: &VaultSettings, me: &str, waker: &Waker) -> Tick {
        let mut candidates = Vec::new();
        if let Some(vault) = vault {
            for id in self.hosts.keys().cloned().collect::<Vec<_>>() {
                let books = self.address_books_of(&id);
                if books.is_empty() {
                    continue;
                }
                let folders = family_folders(addons, &id, &books, settings);
                let families = books.iter().map(|l| family_of(vault, settings, &folders, l)).collect();
                let idle = !self.scheduler.busy_for(&id) && self.hosts.get(&id).is_some_and(|r| r.services.all_written());
                candidates.push(Candidate { here: self.syncs_here(&vault.root, &id, me), addon: id, families, idle });
            }
        }
        self.matching.tick(vault, settings, &self.busy, waker, &candidates)
    }
}

/// The family `layout` as the matching reads it: its folder as typed (the book's, the person's choice or the manifest's) checked on the resolved path.
fn family_of(vault: &Vault, settings: &VaultSettings, folders: &HashMap<String, String>, layout: &NoteLayout) -> Family {
    let typed = folders.get(layout.family_name()).cloned().or_else(|| layout.folder.clone());
    let folder = match typed {
        Some(t) => crate::addons::path::addon_path(&vault.root, &settings.addons_folder, SETTING, &t).map(|p| p.into_path_buf()).map_err(|e| e.to_string()),
        None => Err(format!("the family {:?} of an address book declares no folder", layout.family_name())),
    };
    Family { family: layout.family_name().to_string(), folder, identity: layout.identity_keys.clone() }
}

#[cfg(test)]
#[path = "matching_tests.rs"]
mod tests;
