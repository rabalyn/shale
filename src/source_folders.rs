//! The source folders of a vault (NAV-076, ADDON-019, rabalyn/shale#891, #890): the folders that
//! Shale itself fills from an outside source. **The one function that says which folders those
//! are**, for every caller: the Unlinked notes view and the search words `orphan` and
//! `no-backlinks` (QUERY-031) leave them out; the ignore rules, the push check, publishing, the
//! personal-data check and the data usage and retention of external sources (#878) are meant to
//! ask the same list.
//!
//! Every source has its folder **below the addons folder** (ADR-0058, [`crate::addons`]); until the
//! move of existing vaults has run, the folder the vault's own settings name today (the Zammad folders and the
//! saved posts' folder, vault-relative, outside the addons folder) is listed too. **The two global
//! settings, the chat archive folder and the clip folder, are always below the addons folder** and name no old
//! vault folder (ADDON-039): a vault not moved yet finds its old chat and clip notes by type only.
//!
//! A person's own folders are never in it: the notes of their own address book (the people folder)
//! and `z_media/` are theirs (ADDON-015). **Imported mails and events are not found by a folder**
//! (the Import dialog's folder is the person's own, IMP-001): they are marked in their front matter
//! ([`IMPORTED_KEY`], IMP-076) and [`is_imported`] is the one rule that says whether a note is one
//! of them.

use crate::addons::path::{check_addons_name, check_relative};
use crate::config::Config;
use crate::git::ignore::{clean_folder, ZAMMAD_CONTACTS, ZAMMAD_TICKETS};
use crate::vault_state::{BookKind, VaultData};
use std::path::Path;

/// The folder a social post is saved to while the vault has remembered none (the Import dialog's default).
pub const SOCIAL_FOLDER: &str = "Social";

/// Which outside source fills a folder (an addon, ADDON-016; the list is `Source::ALL`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// The saved and archived chats (`chat_archive_folder`, CHAT-412).
    Chat,
    /// The ticket notes of a Zammad account (its `folder`, or `Zammad-Tickets`, ZAM-001).
    ZammadTickets,
    /// The contacts of Zammad: `Zammad-Kontakte` and the folder of every address book of kind `zammad` (ZAM-060).
    ZammadContacts,
    /// The web clipper's folder, while the clip target is this vault (CLIP-057).
    Clips,
    /// The folder of the saved posts (`Social` until another is used).
    SocialImport,
    /// The imported mails and events (`Mail`, with the Import dialog's free subfolders below it).
    MailImport,
}

/// One source folder: vault-relative with `/`, no slash at the ends, and the source that fills it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceFolder {
    pub folder: String,
    pub source: Source,
}

/// The folder of the files that a cleanup keeps for the notes that still link to them, `<addons folder>/shared` (ADDON-032): no
/// source's folder (the name is reserved, ADDON-037), but Shale's own, so the data usage lists it and the ignore rule of the addons
/// folder covers it (ADDON-037). `None` while the addons folder setting is not a usable name.
pub fn shared_folder(vdata: &VaultData) -> Option<String> {
    let addons = check_addons_name(&vdata.settings.addons_folder).ok()?;
    Some(crate::vault::rel_to_string(&addons.as_path().join(crate::addons::shared::SHARED_DIR)))
}

/// The source folders of the vault `vdata` is the data of, from its settings and the global ones,
/// in a fixed order, each folder once (the first source that names it wins). For every source
/// the folder below the addons folder comes first, then the folder the setting names today
/// outside it (until the move has run, ADDON-019, ADDON-027; not for the global chat and clip settings, ADDON-039). A folder that is not a usable vault folder
/// (empty, `..`, absolute, a name a platform cannot hold) is left out, and so is one that is the
/// person's own (the people folder, `z_media/`, ADDON-015). Reads settings only; the disk is
/// touched only to tell whether the clip vault is this one.
pub fn source_folders(vdata: &VaultData, config: &Config) -> Vec<SourceFolder> {
    let addons = check_addons_name(&vdata.settings.addons_folder).ok().map(|p| crate::vault::rel_to_string(p.as_path()));
    let mut out: Vec<SourceFolder> = Vec::new();
    let mut push = |folder: String, source: Source| {
        if !crate::addons::is_own_folder(&vdata.settings, &folder) && !out.iter().any(|o| o.folder == folder) {
            out.push(SourceFolder { folder, source });
        }
    };
    // `value` is the setting: below the addons folder, and (`old`) as before until the move has run (ADDON-027)
    let moved = crate::addons::migrate::is_moved(&vdata.settings);
    let mut add = |value: &str, source: Source, old: bool| {
        // (`shared` is reserved below the addons folder, ADDON-037: it is no source's)
        let sub = check_relative(value).ok().filter(|s| !s.as_path().components().next().is_some_and(|c| c.as_os_str().eq_ignore_ascii_case(crate::addons::shared::SHARED_DIR)));
        if let (Some(addons), Some(sub)) = (&addons, sub) {
            push(format!("{addons}/{}", crate::vault::rel_to_string(sub.as_path())), source);
        }
        if let Some(folder) = clean_folder(value).filter(|_| old && !moved) {
            push(folder, source);
        }
    };
    // the chat archive and clip folders are global and always below the addons folder: no vault reads them as an old vault folder (ADDON-039)
    add(&config.chat_archive_folder, Source::Chat, false);
    add(ZAMMAD_TICKETS, Source::ZammadTickets, true);
    // the folder of each account of the Zammad add-on (EXT-104): empty is the add-on's own folder
    for account in crate::extension::accounts::model::read(&config.addons, "zammad") {
        let folder = account.folder.trim().trim_matches('/');
        add(if folder.is_empty() { "Zammad" } else { folder }, Source::ZammadTickets, true);
    }
    add(ZAMMAD_CONTACTS, Source::ZammadContacts, true);
    for book in vdata.settings.books().iter().filter(|b| b.kind == BookKind::Zammad) {
        // an address book folder is stored with or without slashes at the ends (`book_folders` trims them too)
        add(book.folder.trim().trim_matches('/'), Source::ZammadContacts, true);
    }
    if config.clipper.vault_path(&config.vaults).is_some_and(|v| is_same_vault(&v, &vdata.root)) {
        add(config.clipper.folder(), Source::Clips, false);
    }
    add(if vdata.state.last_social_folder.is_empty() { SOCIAL_FOLDER } else { &vdata.state.last_social_folder }, Source::SocialImport, true);
    // the mail and event import has no folder setting (the Import dialog asks each time, IMP-006): its
    // folder below the addons folder only; a folder the dialog used before is the person's own
    add(Source::MailImport.default_folder(), Source::MailImport, false);
    out
}

/// The folders whose notes the Unlinked notes view and the search words `orphan` and `no-backlinks` leave out (NAV-072,
/// QUERY-031, ADR-0058 §6): **everything below the addons folder** (whichever source or none wrote it) and the old source
/// folders of [`source_folders`] outside it that a vault not moved yet still has (ADDON-019). Vault-relative.
pub fn unlinked_folders(vdata: &VaultData, config: &Config) -> Vec<std::path::PathBuf> {
    let addons = check_addons_name(&vdata.settings.addons_folder).ok().map(|p| crate::vault::rel_to_string(p.as_path()));
    let mut out: Vec<std::path::PathBuf> = addons.iter().map(std::path::PathBuf::from).collect();
    for f in source_folders(vdata, config) {
        let p = std::path::PathBuf::from(&f.folder);
        if !out.iter().any(|o| p.starts_with(o)) {
            out.push(p);
        }
    }
    out
}

/// The front-matter key that marks a note made by the Import dialog from a mail or an event (IMP-076);
/// its value is the day of the import.
pub const IMPORTED_KEY: &str = crate::own::kinds::IMPORTED_KEY;

/// Whether a note's text is an imported note, that is source data like the notes of a source folder
/// (NAV-076): it has the property [`IMPORTED_KEY`] with a value. Older notes get no special handling
/// (an unmarked `type: email` or `type: event` note is the person's own until it is imported again).
/// **The one place of this rule.**
pub fn is_imported(text: &str) -> bool {
    crate::markdown::front_matter_values(text).iter().any(|(k, v)| k == IMPORTED_KEY && v.iter().any(|x| !x.trim().is_empty()))
}

/// Whether two paths name the same vault folder (the clip target is kept as a canonical path).
fn is_same_vault(a: &Path, b: &Path) -> bool {
    a == b || crate::known_vaults::canonical(a) == crate::known_vaults::canonical(b)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vault_state::AddressBook;
    use std::path::PathBuf;

    fn data(dir: &Path) -> VaultData {
        VaultData::load(dir).0
    }

    fn folders(list: &[SourceFolder]) -> Vec<(&str, Source)> {
        list.iter().map(|f| (f.folder.as_str(), f.source)).collect()
    }

    /// A setting's folder as the list names it: below the default addons folder, then as before the move.
    fn both(folder: &'static str, source: Source) -> [(String, Source); 2] {
        [(format!("{}/{folder}", crate::addons::DEFAULT_FOLDER), source), (folder.to_string(), source)]
    }

    fn owned(list: &[SourceFolder]) -> Vec<(String, Source)> {
        list.iter().map(|f| (f.folder.clone(), f.source)).collect()
    }

    // spec: NAV-076
    #[test]
    fn nav_076_the_default_settings_name_the_chat_the_zammad_and_the_social_folders_and_not_the_people_folder() {
        let dir = test_dir::TestDir::new("srcfolders-default");
        let list = source_folders(&data(&dir), &Config::default());
        // the chat folder is below the addons folder only (ADDON-039); the others are listed outside it as well until the move
        let want: Vec<(String, Source)> = [(format!("{}/Chat", crate::addons::DEFAULT_FOLDER), Source::Chat)]
            .into_iter()
            .chain(both("Zammad-Tickets", Source::ZammadTickets))
            .chain(both("Zammad-Kontakte", Source::ZammadContacts))
            .chain(both("Social", Source::SocialImport))
            .chain([("addons/Mail".to_string(), Source::MailImport)])
            .collect();
        assert_eq!(owned(&list), want);
    }

    // spec: NAV-076
    #[test]
    fn nav_076_every_setting_that_names_a_folder_is_read_and_a_folder_named_twice_is_listed_once() {
        let dir = test_dir::TestDir::new("srcfolders-all");
        let mut vdata = data(&dir);
        vdata.settings.address_books = vec![
            AddressBook { name: "Mine".into(), folder: "Leute".into(), kind: BookKind::Own, ..Default::default() },
            AddressBook { name: "Support".into(), folder: "/Kunden/Zammad/".into(), kind: BookKind::Zammad, ..Default::default() },
            AddressBook { name: "Again".into(), folder: "Tickets/A".into(), kind: BookKind::Zammad, ..Default::default() },
        ];
        vdata.state.last_import_folder = "Post/Eingang".into();
        vdata.state.last_social_folder = "Feeds".into();
        let mut config = Config { chat_archive_folder: "Chat".into(), ..Default::default() };
        let mut account = crate::extension::accounts::Account::new(&Default::default());
        (account.id, account.name, account.folder) = ("A".into(), "A".into(), "Tickets/A".into());
        crate::extension::accounts::model::upsert(&mut config.addons, "zammad", account);
        // the clip target is another vault: its folder is not one here
        let other = PathBuf::from("/nowhere/else");
        config.clipper.change(other, "Clips".into());
        let list = source_folders(&vdata, &config);
        let want: Vec<(String, Source)> = [("addons/Chat".to_string(), Source::Chat)]
            .into_iter()
            .chain(both("Zammad-Tickets", Source::ZammadTickets))
            .chain(both("Tickets/A", Source::ZammadTickets))
            .chain(both("Zammad-Kontakte", Source::ZammadContacts))
            .chain(both("Kunden/Zammad", Source::ZammadContacts))
            .chain(both("Feeds", Source::SocialImport))
            .chain([("addons/Mail".to_string(), Source::MailImport)])
            .collect();
        assert_eq!(owned(&list), want, "the own book Leute is not a source; Tickets/A is named twice and listed once; the chat folder is read below the addons folder only; the clips go to another vault; the last import folder is not one");
        // the clip target is this vault
        config.clipper.change(dir.to_path_buf(), "Clips".into());
        let with_clips = source_folders(&vdata, &config);
        assert!(with_clips.contains(&SourceFolder { folder: "addons/Clips".into(), source: Source::Clips }));
        assert!(!with_clips.iter().any(|f| f.folder == "Clips" || f.folder == "Chat"), "the two global settings name no old vault folder (ADDON-039): {with_clips:?}");
    }

    // spec: NAV-076
    #[test]
    fn nav_076_a_folder_that_is_no_vault_folder_is_left_out() {
        let dir = test_dir::TestDir::new("srcfolders-bad");
        let mut vdata = data(&dir);
        vdata.state.last_import_folder = "../outside".into();
        let config = Config { chat_archive_folder: String::new(), ..Default::default() };
        let list = source_folders(&vdata, &config);
        assert!(list.iter().all(|f| f.source != Source::Chat && f.folder != "../outside"), "{list:?}");
    }

    // spec: ADDON-019, NAV-076
    #[test]
    fn addon_019_every_source_has_its_folder_below_the_addons_folder_of_the_vault() {
        let dir = test_dir::TestDir::new("srcfolders-addons");
        let mut vdata = data(&dir);
        vdata.settings.addons_folder = "Extras/Auto".into();
        let list = source_folders(&vdata, &Config::default());
        for source in [Source::Chat, Source::ZammadTickets, Source::ZammadContacts, Source::SocialImport, Source::MailImport] {
            assert!(list.iter().any(|f| f.source == source && f.folder == format!("Extras/Auto/{}", source.default_folder())), "{source:?}: {list:?}");
        }
        assert!(list.iter().all(|f| !f.folder.starts_with("addons/")), "the default folder is not used when the vault names another: {list:?}");
        // an addons folder that is no folder gives no folder below it, and the old folders stay listed
        vdata.settings.addons_folder = "../out".into();
        let list = source_folders(&vdata, &Config::default());
        assert_eq!(folders(&list), [("Zammad-Tickets", Source::ZammadTickets), ("Zammad-Kontakte", Source::ZammadContacts), ("Social", Source::SocialImport)]);
    }

    // spec: ADDON-015, ADDON-019
    #[test]
    fn addon_015_the_people_folder_and_the_media_folder_are_no_source_folders() {
        let dir = test_dir::TestDir::new("srcfolders-own");
        let mut vdata = data(&dir);
        vdata.settings.address_books =
            vec![AddressBook { name: "Mine".into(), folder: "Leute".into(), kind: BookKind::Own, ..Default::default() }, AddressBook { name: "Support".into(), folder: "Leute/Zammad".into(), kind: BookKind::Zammad, ..Default::default() }];
        vdata.state.last_social_folder = "z_media/posts".into();
        let list = source_folders(&vdata, &Config::default());
        assert!(list.iter().all(|f| !f.folder.starts_with("Leute") && !f.folder.starts_with("z_media")), "{list:?}");
        // the same folder names below the addons folder are fine: they are not the person's
        assert!(list.iter().any(|f| f.folder == "addons/Leute/Zammad" && f.source == Source::ZammadContacts), "{list:?}");
    }

    // spec: NAV-076
    #[test]
    fn nav_076_the_last_import_folder_is_no_source_folder() {
        let dir = test_dir::TestDir::new("srcfolders-import");
        let mut vdata = data(&dir);
        vdata.state.last_import_folder = "Notes".into();
        let list = source_folders(&vdata, &Config::default());
        assert!(list.iter().all(|f| f.folder != "Notes"), "{list:?}");
    }

    // spec: NAV-076
    #[test]
    fn nav_076_only_a_note_with_the_mark_is_imported() {
        assert!(is_imported("---\ntype: event\nimported: 2026-12-01\n---\n\n# E\n"), "marked");
        assert!(!is_imported("---\ntype: email\nsubject: \"x\"\n---\n"), "an older mail note is the person's own");
        assert!(!is_imported("---\ntype: event\nstart: 2026-12-02 10:00\n---\n"), "an older event is the person's own");
        assert!(!is_imported("---\nimported:\n---\n"), "an empty mark is no mark");
        assert!(!is_imported("# Plain\n\nimported: 2026-12-01\n"), "no front matter");
        assert!(!is_imported("---\ntype: files\n---\n"), "files and text are the person's own");
    }
}
