//! The accounts' side of the logins registry (EXT-194): which login an account names, the account as an add-on is told of it, and which accounts
//! use a login. The registry itself, its entries and its keyring entries are `crate::logins`; the credential built from a login is
//! `credential.rs`.
//!
//! An add-on's `account_schema` may declare a field of the kind `login`, whose id is [`crate::logins::FIELD`]; its value in an account is the id of a
//! login. Two add-ons that name the same login learn nothing of each other: each is sent only its own account's record.

use super::model::{self, Account};
use crate::logins::{self, Login};
use serde_json::{json, Map, Value};

/// The key, beside the login's id in the account's values, under which the add-on is told the login's name.
pub const LOGIN_NAME: &str = "login_name";

/// The login the account names (the value of its `login` field), when the registry has it.
pub fn login_of<'a>(account: &Account, registry: &'a [Login]) -> Option<&'a Login> {
    let id = account.values.get(logins::FIELD)?.as_str()?;
    logins::find(registry, id)
}

/// The account as the add-on is told of it and as the connection is made for it: the login's address is the account's `url`, and the
/// login's name stands beside its id. The password is not here and never is (EXT-194, EXT-018). An account that names no login of the
/// registry is as it was.
pub fn resolve(account: &Account, registry: &[Login]) -> Account {
    let Some(login) = login_of(account, registry) else { return account.clone() };
    let mut resolved = account.clone();
    resolved.url = login.base();
    resolved.values.insert(LOGIN_NAME.to_string(), json!(login.name));
    resolved
}

/// The accounts of every add-on that name the login `id`: the add-on's id and the account's name (its id when it has none), in the order of
/// the add-ons and of the file.
pub fn users_of(addons: &Map<String, Value>, id: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for addon in addons.keys() {
        for account in model::read(addons, addon).into_iter().filter(|a| a.values.get(logins::FIELD).and_then(Value::as_str) == Some(id)) {
            let name = if account.name.trim().is_empty() { account.id.clone() } else { account.name.trim().to_string() };
            out.push((addon.clone(), name));
        }
    }
    out
}

/// Why the login `id` cannot be removed: the accounts that use it, in words; none when nothing does (EXT-194).
pub fn removal_blocked(addons: &Map<String, Value>, id: &str) -> Option<String> {
    let users = users_of(addons, id);
    if users.is_empty() {
        return None;
    }
    let list: Vec<String> = users.iter().map(|(addon, name)| format!("{name} ({})", crate::extension::app::page::title_of(addon))).collect();
    Some(format!("This login is used by {}. Remove those accounts or give them another login first.", list.join(", ")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use shale_source_protocol::AccountSchema;

    fn login(id: &str, name: &str, url: &str) -> Login {
        Login { id: id.into(), name: name.into(), url: url.into(), user: "ada".into() }
    }

    fn account(id: &str, name: &str, login_id: &str) -> Account {
        let mut a = Account::new(&AccountSchema::default());
        a.id = id.into();
        a.name = name.into();
        a.values.insert(logins::FIELD.into(), json!(login_id));
        a
    }

    // spec: EXT-194
    #[test]
    fn ext_194_an_account_that_names_a_login_is_told_the_logins_address_and_name_and_never_the_password() {
        let registry = vec![login("work", "Work server", "https://dav.example.com/")];
        let named = account("a1", "Calendars", "work");
        assert_eq!(login_of(&named, &registry).map(|l| l.id.as_str()), Some("work"));
        let told = resolve(&named, &registry);
        assert_eq!(told.url, "https://dav.example.com", "the login's address, without the trailing slash");
        assert_eq!((told.values[logins::FIELD].clone(), told.values[LOGIN_NAME].clone()), (json!("work"), json!("Work server")));
        assert!(!serde_json::to_string(&told.to_value()).unwrap().contains("password"));
        // a login that is not in the registry (removed by hand) and an account with none: as they were
        assert_eq!(resolve(&account("a2", "Orphan", "gone"), &registry), account("a2", "Orphan", "gone"));
        assert!(login_of(&Account::new(&AccountSchema::default()), &registry).is_none());
    }

    // spec: EXT-194
    #[test]
    fn ext_194_the_accounts_of_two_add_ons_that_use_one_login_are_told_apart_and_a_login_in_use_is_not_removed() {
        let mut addons = Map::new();
        model::write(&mut addons, "caldav", &[account("c1", "Work calendars", "work"), account("c2", "Private", "home")]);
        model::write(&mut addons, "carddav", &[account("d1", "", "work")]);
        let users = users_of(&addons, "work");
        assert_eq!(users, vec![("caldav".to_string(), "Work calendars".to_string()), ("carddav".to_string(), "d1".to_string())]);
        assert!(users_of(&addons, "nobody").is_empty());
        let why = removal_blocked(&addons, "work").expect("a login in use is not removed");
        assert!(why.contains("Work calendars") && why.contains("d1") && why.contains("Remove those accounts"), "{why}");
        assert!(removal_blocked(&addons, "nobody").is_none());
        // each add-on's own record never carries the other's account
        assert_eq!(model::read(&addons, "caldav").len(), 2);
        assert_eq!(model::read(&addons, "carddav").len(), 1);
    }
}
