//! The addons folder (ADR-0058, #890, spec `docs/spec/addons.md`): everything a source syncs,
//! imports or caches into a vault (an **addon**) lives below one folder of the vault, in one
//! dated layout.
//!
//! - this file: the per-vault setting (ADDON-001), the list of addons and their default folders
//!   (ADDON-016), the path of an addon's setting (ADDON-002), and what is not an addon (ADDON-015);
//! - [`path`]: the checks of the addons folder and of every path below it (ADDON-003 to ADDON-007);
//! - [`defaults`]: the add-ons that ship switched on are switched on once (EXT-144);
//! - [`global`]: the one-time conversion of the two global source settings, the chat archive and clip folders (ADDON-039);
//! - [`layout`]: the dated folders and names (ADDON-009, ADDON-010, ADDON-013, ADDON-026);
//! - [`setting`]: changing the setting in Settings → Vault (ADDON-008);
//! - `layout_note`: the layout notes of an add-on that declares a `note_layout` (EXT-095 to EXT-101), and `retire`: its
//!   listing and the one removal path of its notes (EXT-102);
//! - [`shared`]: the neutral `shared/` folder that a cleanup moves a still-linked file to (ADDON-032 to ADDON-034, ADDON-037);
//! - [`migrate_zammad`]: the automatic, once-only move of an install of the built-in Zammad to the add-on (EXT-108);
//! - [`migrate`]: the one-time move of existing vaults, the one module that moves a note of a source (ADDON-020 to ADDON-030).
//!
//! The list of the source folders of a vault (ADDON-019) is [`crate::source_folders`].

pub mod defaults;
pub mod global;
pub mod layout;
pub mod layout_note;
pub mod migrate;
pub mod migrate_xwiki;
pub mod migrate_zammad;
pub mod moved_out;
pub mod path;
pub mod retire;
pub mod setting;
pub mod shared;

#[cfg(test)]
mod layout_tests;
#[cfg(test)]
mod migrate_fault_tests;
#[cfg(test)]
mod migrate_tests;
#[cfg(test)]
mod migrate_zammad_tests;
#[cfg(test)]
mod mod_tests;
#[cfg(test)]
mod path_tests;
#[cfg(test)]
mod setting_tests;
#[cfg(test)]
mod shared_tests;

use crate::source_folders::Source;
use crate::vault_path::VaultPath;
use crate::vault_state::{BookKind, VaultSettings};
use std::path::Path;

/// The addons folder of a vault that has not set another (ADDON-001).
pub const DEFAULT_FOLDER: &str = "addons";

/// Whether `folder` is the default, for the settings file to leave it out.
pub fn is_default_folder(folder: &String) -> bool {
    folder == DEFAULT_FOLDER
}

impl Source {
    /// The addons (ADDON-016): the Zammad tickets, the Zammad address book, the chat archive, the
    /// mail and event import, the social import and the web clipper. A later source is an addon
    /// unless its own spec row says otherwise, and is added here.
    #[cfg(test)]
    pub const ALL: [Source; 6] = [Source::ZammadTickets, Source::ZammadContacts, Source::Chat, Source::MailImport, Source::SocialImport, Source::Clips];

    /// The folder below the addons folder that the source uses until a setting names another
    /// (ADR-0058 §1.3): `Mail`, `Social`, `Chat`, `Clips`, `Zammad-Tickets`, `Zammad-Kontakte`.
    pub fn default_folder(self) -> &'static str {
        match self {
            Source::MailImport => "Mail",
            Source::SocialImport => crate::source_folders::SOCIAL_FOLDER,
            Source::Chat => "Chat",
            Source::Clips => "Clips",
            Source::ZammadTickets => crate::git::ignore::ZAMMAD_TICKETS,
            Source::ZammadContacts => crate::git::ignore::ZAMMAD_CONTACTS,
        }
    }

    /// What the setting of the source's folder is called in a refusal (ADDON-006).
    pub fn setting_name(self) -> &'static str {
        match self {
            Source::MailImport => "Mail import folder",
            Source::SocialImport => "Social import folder",
            Source::Chat => "Chat archive folder",
            Source::Clips => "Clip folder",
            Source::ZammadTickets => "Zammad account folder",
            Source::ZammadContacts => "Zammad address book folder",
        }
    }
}

/// The folder of an addon's setting `value` (relative to the addons folder, ADDON-002) of the vault
/// at `root`, as a vault-relative path: checked as text and on the resolved path, every time it is
/// used (ADDON-006). An empty `value` is the source's default folder. A refusal names the setting
/// and nothing is written; the caller stops that one action.
pub fn source_path(root: &Path, settings: &VaultSettings, source: Source, value: &str) -> Result<VaultPath, path::AddonPathError> {
    let value = if value.trim().is_empty() { source.default_folder() } else { value };
    path::addon_path(root, &settings.addons_folder, source.setting_name(), value)
}

/// Whether the vault-relative `folder` is the person's own and so no addon (ADDON-015): the folder
/// of an address book of their own (the people folder, PPL-001) or the media folder of the vault (VAULT-053, `z_media/` by
/// default, and the old default after a change), or a folder below one of them. The addons code never moves or counts what is in them.
pub fn is_own_folder(settings: &VaultSettings, folder: &str) -> bool {
    let below = |own: &str| folder == own || folder.strip_prefix(own).is_some_and(|rest| rest.starts_with('/'));
    below(&settings.media.effective().dir)
        || below(crate::media::folder::DEFAULT_DIR)
        || settings.books().iter().filter(|b| b.kind == BookKind::Own).filter_map(|b| path::check_relative(&b.folder).ok()).any(|own| below(&crate::vault::rel_to_string(own.as_path())))
}
