//! The folder of each account's notes below the addons folder (ZAM-045, EXT-099, EXT-104): an account's notes go below **that
//! account's own folder** (the `folder` of its record, checked as text when it was saved and again on the resolved path each time
//! it is used, ADDON-006), not one folder for the whole add-on. An account whose record names none has the add-on's own folder
//! (EXT-038). [`Propose`](super::propose::Propose) writes below it and the retirement of [`VaultService`](super::vault::VaultService)
//! lists and retires in it, so the two always look where the other wrote.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

/// The account folders of one add-on.
pub struct AccountFolders {
    /// The add-on's own folder below the addons folder.
    own: String,
    by_account: Mutex<HashMap<String, String>>,
}

impl AccountFolders {
    /// `own` is the add-on's folder, which an account that names none uses.
    pub fn new(own: &str) -> Arc<AccountFolders> {
        Arc::new(AccountFolders { own: own.to_string(), by_account: Mutex::new(HashMap::new()) })
    }

    /// The folders the accounts name, by account id; what an earlier call set is dropped (an account that is removed leaves no entry).
    pub fn set(&self, folders: HashMap<String, String>) {
        *self.by_account.lock().unwrap_or_else(|e| e.into_inner()) = folders;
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
}
