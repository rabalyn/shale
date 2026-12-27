//! The folders that add-ons and the core sources write into (EXT-120, EXT-111, ADDON-006): a family folder of an add-on may not lie inside or hold
//! a folder that another installed add-on or a core source of Shale is configured to write into, or the two would take each other's notes
//! for their own. [`Claims`] keeps what the settings name now: for each installed add-on the folders of its accounts and families (the
//! person's renames included, EXT-038, EXT-111), and the folders of the core sources ([`crate::source_folders::source_folders`], the one list of
//! them). The check is made when the add-on is to be started ([`AddonsApp::layout_collision`]) and at every write (the started add-ons are told
//! the folders of the others, [`super::services::Services::set_other_folders`]), against the configured values, not against fixed names.

use super::matching::family_folders;
use super::page::{name_of, title_of};
use super::AddonsApp;
use crate::addons::layout_note::collide::{folder_overlap, setting_of, Claim};
use crate::addons::path::check_addons_name;
use crate::extension::accounts::model;
use crate::extension::services::folders::AccountFolders;
use crate::source_folders::{Source, SourceFolder};
use crate::vault_state::{AddressBook, VaultSettings};
use serde_json::{Map, Value};
use shale_source_protocol::{Manifest, NoteLayout};
use std::collections::BTreeMap;

/// The folders one add-on writes into, below the addons folder as typed.
#[derive(Default, Debug)]
struct Folders {
    /// The folder of each family for each account, with the setting that holds it.
    families: Vec<(String, String)>,
    /// The folder of each account.
    accounts: Vec<String>,
}

/// What the claims were made from: when it is the same, they are the same.
#[derive(PartialEq)]
struct Inputs {
    addons: Map<String, Value>,
    addons_folder: String,
    books: Vec<AddressBook>,
    core: Vec<SourceFolder>,
}

/// The folders written into by the installed add-ons and the core sources.
#[derive(Default)]
pub struct Claims {
    made_from: Option<Inputs>,
    by_addon: BTreeMap<String, Folders>,
    /// The core sources' folders, below the addons folder as the vault names them.
    core: Vec<(Source, String)>,
}

/// The core source in words, for a refusal.
fn words(source: Source) -> &'static str {
    match source {
        Source::Chat => "Shale's chat archive",
        Source::ZammadTickets => "Shale's Zammad tickets",
        Source::ZammadContacts => "Shale's Zammad contacts",
        Source::Clips => "Shale's web clipper",
        Source::SocialImport => "Shale's saved posts",
        Source::MailImport => "Shale's mail and event import",
    }
}

impl Claims {
    /// The folders everything but add-on `id` writes into: the other add-ons' (accounts and families) and the core sources'. The two Zammad core
    /// sources are left out: the source is the add-on `zammad` now (EXT-108), whose folders are among the add-ons' when it is installed.
    pub fn others(&self, id: &str) -> Vec<Claim> {
        let mut out: Vec<Claim> = Vec::new();
        for (other, folders) in self.by_addon.iter().filter(|(other, _)| other.as_str() != id) {
            let all = folders.accounts.iter().chain(folders.families.iter().map(|(_, folder)| folder));
            for folder in all {
                let claim = Claim { owner: format!("the add-on {}", title_of(other)), folder: folder.clone() };
                if !out.contains(&claim) {
                    out.push(claim);
                }
            }
        }
        let is_zammad = |source: Source| matches!(source, Source::ZammadTickets | Source::ZammadContacts);
        out.extend(self.core.iter().filter(|(source, _)| !is_zammad(*source)).map(|(source, folder)| Claim { owner: words(*source).to_string(), folder: folder.clone() }));
        out
    }

    /// Why a family folder of add-on `id` cannot be used because of the folders others write into, or none.
    pub fn family_overlap(&self, id: &str) -> Option<String> {
        let others = self.others(id);
        self.by_addon.get(id)?.families.iter().find_map(|(setting, folder)| folder_overlap(setting, folder, &others))
    }
}

/// The folders add-on `id` is configured to write into: for each account (or the add-on's own folder when it has none) the account's folder and the
/// folder of each family, as the writes resolve them.
fn configured(id: &str, manifest: Option<&Manifest>, addons: &Map<String, Value>, settings: &VaultSettings) -> Folders {
    let layouts: Vec<NoteLayout> = manifest.map(|m| m.layouts().into_iter().cloned().collect()).unwrap_or_default();
    let books: Vec<NoteLayout> = layouts.iter().filter(|l| l.address_book.is_some()).cloned().collect();
    let accounts = model::read(addons, id);
    let folders = AccountFolders::new(&name_of(id));
    folders.set(accounts.iter().map(|a| (a.id.clone(), a.folder.clone())).collect());
    folders.set_families(family_folders(addons, id, &books, settings));
    let mut ids: Vec<String> = accounts.into_iter().map(|a| a.id).collect();
    if ids.is_empty() {
        ids.push(String::new());
    }
    let mut out = Folders::default();
    for account in &ids {
        out.accounts.push(folders.of(account));
        out.families.extend(layouts.iter().map(|l| (setting_of(l), folders.family(l, account))));
    }
    out
}

impl AddonsApp {
    /// Makes the claims from the settings (`addons` is the settings file's table, `core` the core sources' folders of the open vault) when they are not the ones
    /// they were made from, or `force`d (before an add-on starts, since an install changes what is there), and tells the started add-ons the
    /// folders of the others.
    pub fn refresh_claims(&mut self, addons: &Map<String, Value>, settings: &VaultSettings, core: Vec<SourceFolder>, force: bool) {
        let inputs = Inputs { addons: addons.clone(), addons_folder: settings.addons_folder.clone(), books: settings.books(), core };
        if !force && self.claims.made_from.as_ref() == Some(&inputs) {
            return;
        }
        let below = check_addons_name(&inputs.addons_folder).ok().map(|p| format!("{}/", crate::vault::rel_to_string(p.as_path())));
        let core = inputs.core.iter().filter_map(|f| Some((f.source, f.folder.strip_prefix(below.as_deref()?)?.to_string()))).collect();
        let by_addon = self.installed().into_iter().map(|s| (s.id.clone(), configured(&s.id, self.env.installer.manifest(&s.id).as_ref(), addons, settings))).collect();
        self.claims = Claims { made_from: Some(inputs), by_addon, core };
        for (id, running) in &self.hosts {
            running.services.set_other_folders(self.claims.others(id));
        }
    }
}
