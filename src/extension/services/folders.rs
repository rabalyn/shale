//! The folder of each account's notes below the addons folder (ZAM-045, EXT-099, EXT-104): an account's notes go below **that
//! account's own folder** (the `folder` of its record, checked as text when it was saved and again on the resolved path each time
//! it is used, ADDON-006), not one folder for the whole add-on. An account whose record names none has the add-on's own folder
//! (EXT-038). [`Propose`](super::propose::Propose) writes below it and the retirement of [`VaultService`](super::vault::VaultService)
//! lists and retires in it, so the two always look where the other wrote.
//!
//! A **family** of notes (EXT-111) has its own folder: a `folder` below the addons folder shared by every account (which the person may rename:
//! `addons.<id>.folders.<family>`, or as the folder of the book of an address-book family, EXT-114), a `subfolder` below the account's folder, or,
//! with neither, the account's folder (the main family as in EXT-099). [`AccountFolders::family`] says which, and
//! [`AccountFolders::others`] the folders of the other families, which the scan of a family skips.

use crate::addons::layout_note::collide::{folder_overlap, setting_of, Claim};
use crate::addons::layout_note::Families;
use serde_json::{Map, Value};
use shale_source_protocol::NoteLayout;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

/// The account folders of one add-on.
pub struct AccountFolders {
    /// The add-on's own folder below the addons folder.
    own: String,
    by_account: Mutex<HashMap<String, String>>,
    /// The folder the person chose for a family (EXT-111), by family name.
    by_family: Mutex<HashMap<String, String>>,
    /// The folders that other add-ons and the core sources write into: a family folder may not lie inside or hold one (EXT-120).
    others: Mutex<Vec<Claim>>,
    /// Counts the changes of the three tables above, so a reader that cached something resolved from them knows when to resolve again (EXT-118).
    generation: AtomicU64,
}

impl AccountFolders {
    /// `own` is the add-on's folder, which an account that names none uses.
    pub fn new(own: &str) -> Arc<AccountFolders> {
        Arc::new(AccountFolders { own: own.to_string(), by_account: Mutex::new(HashMap::new()), by_family: Mutex::new(HashMap::new()), others: Mutex::new(Vec::new()), generation: AtomicU64::new(0) })
    }

    /// The folders the accounts name, by account id; what an earlier call set is dropped (an account that is removed leaves no entry).
    pub fn set(&self, folders: HashMap<String, String>) {
        self.replace(&self.by_account, folders);
    }

    /// The folders the person chose for families, by family name (`addons.<id>.folders.<family>`, the folder of an address book): what an earlier
    /// call set is dropped. Only a family that declares a `folder` has one to rename.
    pub fn set_families(&self, folders: HashMap<String, String>) {
        self.replace(&self.by_family, folders);
    }

    /// The folders that other add-ons and the core sources write into (EXT-120): what an earlier call set is dropped.
    pub fn set_others(&self, claims: Vec<Claim>) {
        self.replace(&self.others, claims);
    }

    /// How often the folders changed (EXT-118): the same while nothing a folder resolves from was set to another value.
    pub fn generation(&self) -> u64 {
        self.generation.load(Ordering::SeqCst)
    }

    fn replace<T: PartialEq>(&self, table: &Mutex<T>, value: T) {
        let mut table = table.lock().unwrap_or_else(|e| e.into_inner());
        if *table != value {
            *table = value;
            self.generation.fetch_add(1, Ordering::SeqCst);
        }
    }

    /// Why the folder of `layout`'s family for `account` cannot be written, because it lies inside or holds a folder that another add-on or a
    /// core source writes into (EXT-120, EXT-111); none when it is free. The reason names the setting.
    pub fn overlap(&self, layout: &NoteLayout, account: &str) -> Option<String> {
        folder_overlap(&setting_of(layout), &self.family(layout, account), &self.others.lock().unwrap_or_else(|e| e.into_inner()))
    }

    /// The folder of `layout`'s family for `account`, as typed (relative to the addons folder): the person's choice or the manifest's `folder`;
    /// `<account folder>/<subfolder>`; or the account's folder (EXT-111).
    pub fn family(&self, layout: &NoteLayout, account: &str) -> String {
        let chosen = layout.folder.as_ref().and_then(|_| self.by_family.lock().unwrap_or_else(|e| e.into_inner()).get(layout.family_name()).map(|f| f.trim().to_string()).filter(|f| !f.is_empty()));
        match (chosen, &layout.folder, &layout.subfolder) {
            (Some(chosen), _, _) => chosen,
            (None, Some(folder), _) => folder.trim().to_string(),
            (None, None, Some(sub)) => format!("{}/{}", self.of(account), sub.trim()),
            (None, None, None) => self.of(account),
        }
    }

    /// The folders of the families other than `layout`'s, for `account`: the scan of a family leaves them out (EXT-111).
    pub fn others(&self, layout: &NoteLayout, families: &Families, account: &str) -> Vec<String> {
        families.others(layout).map(|l| self.family(l, account)).collect()
    }

    /// The add-on's own folder.
    pub fn own(&self) -> &str {
        &self.own
    }

    /// The folder of `account`'s notes as the person typed it (relative to the addons folder): the account's own when it names
    /// one, else the add-on's.
    pub fn of(&self, account: &str) -> String {
        let named = self.by_account.lock().unwrap_or_else(|e| e.into_inner()).get(account).map(|f| f.trim().to_string()).filter(|f| !f.is_empty());
        named.unwrap_or_else(|| self.own.clone())
    }
}

/// The folders the person chose for the families of add-on `addon`: the table `addons.<addon>.folders` of the settings file, a name per family
/// (EXT-111). Anything that is not a text is left out.
pub fn chosen(addons: &Map<String, Value>, addon: &str) -> HashMap<String, String> {
    let table = addons.get(addon).and_then(|t| t.get("folders")).and_then(Value::as_object);
    table.into_iter().flatten().filter_map(|(family, v)| v.as_str().map(|f| (family.clone(), f.to_string()))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: EXT-099, ZAM-045
    #[test]
    fn ext_099_an_account_has_its_own_folder_and_one_that_names_none_has_the_add_ons() {
        let f = AccountFolders::new("Zammad");
        assert_eq!((f.of("a"), f.own()), ("Zammad".to_string(), "Zammad"));
        f.set(HashMap::from([("a".to_string(), "Zammad-Tickets".to_string()), ("b".to_string(), "  ".to_string()), ("c".to_string(), " Support/Tickets ".to_string())]));
        assert_eq!((f.of("a"), f.of("b"), f.of("c"), f.of("ghost")), ("Zammad-Tickets".into(), "Zammad".into(), "Support/Tickets".into(), "Zammad".into()));
        f.set(HashMap::new());
        assert_eq!(f.of("a"), "Zammad", "an account that was removed has no folder of its own any more");
    }

    // spec: EXT-038
    // spec: EXT-111
    #[test]
    fn ext_111_a_family_has_its_folder_below_the_addons_folder_or_below_the_account_and_the_main_family_keeps_the_account_folder() {
        use crate::addons::layout_note::{contact_layout, zammad_layout};
        let (ticket, contact) = (zammad_layout(), contact_layout());
        let families = Families::new(vec![ticket.clone(), contact.clone()]).unwrap();
        let f = AccountFolders::new("Zammad");
        f.set(HashMap::from([("a".to_string(), "Zammad-Work".to_string())]));
        assert_eq!((f.family(&ticket, "a"), f.family(&ticket, "b")), ("Zammad-Work".into(), "Zammad".into()), "the main family keeps the account's folder (EXT-099)");
        assert_eq!((f.family(&contact, "a"), f.family(&contact, "b")), ("Zammad-Kontakte".into(), "Zammad-Kontakte".into()), "a `folder` is shared by every account");
        let mut sub = contact.clone();
        sub.folder = None;
        sub.subfolder = Some("People".into());
        assert_eq!((f.family(&sub, "a"), f.family(&sub, "b")), ("Zammad-Work/People".into(), "Zammad/People".into()), "a `subfolder` is below the account's folder");
        // the person's choice replaces the folder of a family that has one, and nothing else
        f.set_families(HashMap::from([("contact".to_string(), " Kontakte/Zammad ".to_string()), ("default".to_string(), "Ignored".to_string())]));
        assert_eq!((f.family(&contact, "a"), f.family(&ticket, "a")), ("Kontakte/Zammad".into(), "Zammad-Work".into()));
        f.set_families(HashMap::from([("contact".to_string(), "  ".to_string())]));
        assert_eq!(f.family(&contact, "a"), "Zammad-Kontakte", "an empty choice is none");
        // the folders of the other families, which a scan leaves out
        assert_eq!(f.others(&ticket, &families, "a"), ["Zammad-Kontakte"]);
        assert_eq!(f.others(&contact, &families, "a"), ["Zammad-Work"]);
        // the table of the settings file
        let addons: Map<String, Value> = serde_json::from_value(serde_json::json!({"zammad": {"folders": {"contact": "Kontakte", "x": 5}}, "other": 1})).unwrap();
        assert_eq!(chosen(&addons, "zammad"), HashMap::from([("contact".to_string(), "Kontakte".to_string())]));
        assert!(chosen(&addons, "other").is_empty() && chosen(&addons, "none").is_empty());
    }
}
