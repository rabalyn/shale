use super::*;

fn name(addon: &str, account: &str, n: &str) -> Name {
    Name::new(addon, account, n).unwrap()
}

// spec: EXT-049
#[test]
fn ext_049_a_secret_is_named_by_addon_account_and_name() {
    let n = name("mail-extra", "ada@example.com", "token");
    assert_eq!(n.keyring_name(), "shale-addon/mail-extra/ada@example.com/token");
    assert_eq!((n.addon(), n.name()), ("mail-extra", "token"));
    for (addon, account, secret) in [("Bad", "a", "t"), ("", "a", "t"), ("x", "a", "T"), ("x", "a", "a/b"), ("x", "", "t"), ("x", "a\0", "t")] {
        assert!(Name::new(addon, account, secret).is_err(), "{addon:?} {account:?} {secret:?}");
    }
    assert!(Name::new("x", &"a".repeat(MAX_ACCOUNT + 1), "t").is_err());
    assert!(Name::new("x", &"a".repeat(MAX_ACCOUNT), "t").is_ok());
}

// spec: EXT-049
#[test]
fn ext_049_two_addons_never_share_an_entry_and_the_old_names_are_not_touched() {
    assert!(put(&name("ext-one", "acct-iso", "token"), None, "one"));
    assert!(put(&name("ext-two", "acct-iso", "token"), None, "two"));
    assert_eq!(get(&name("ext-one", "acct-iso", "token"), None).as_ref().map(|s| s.expose()), Some("one"));
    assert_eq!(get(&name("ext-two", "acct-iso", "token"), None).as_ref().map(|s| s.expose()), Some("two"));
    assert_eq!(get(&name("ext-one", "acct-iso", "other"), None), None, "another name of the same account");
    assert_eq!(get(&name("ext-one", "acct-iso-2", "token"), None), None, "another account");
    assert_eq!(backend::lookup("shale-mail", "acct-iso", "token"), None, "not an entry of a built-in source");
    remove(&name("ext-one", "acct-iso", "token"), None);
    assert_eq!(get(&name("ext-one", "acct-iso", "token"), None), None);
    assert_eq!(get(&name("ext-two", "acct-iso", "token"), None).as_ref().map(|s| s.expose()), Some("two"), "the other addon keeps its own");
    remove(&name("ext-two", "acct-iso", "token"), None);
}

// spec: EXT-049
#[test]
fn ext_049_an_entry_under_the_old_name_is_read_moved_and_cleared() {
    let n = name("shale", "mail:acct-mig", "password");
    let old = Legacy { app: "shale-mail", server: "acct-mig", user: "password" };
    assert!(backend::store(old.app, old.server, old.user, "old-secret"));
    assert_eq!(get(&n, Some(old)).as_ref().map(|s| s.expose()), Some("old-secret"), "the stored secret keeps working");
    assert_eq!(backend::lookup(old.app, old.server, old.user), None, "the old entry is gone once the new one is there");
    assert_eq!(get(&n, None).as_ref().map(|s| s.expose()), Some("old-secret"), "found under the new name alone");
    // a new entry wins over an old one that is still there
    assert!(backend::store(old.app, old.server, old.user, "stale"));
    assert_eq!(get(&n, Some(old)).as_ref().map(|s| s.expose()), Some("old-secret"));
    remove(&n, Some(old));
    assert_eq!((get(&n, Some(old)), backend::lookup(old.app, old.server, old.user)), (None, None), "remove clears both names");
}

// spec: EXT-049
#[test]
fn ext_049_a_keyring_that_refuses_the_new_entry_keeps_the_old_one() {
    // the pretend keyring refuses an account that has the word of `NO_KEYRING_ACCOUNT`
    let n = name("shale", &format!("mail:{}-keep", crate::secrets::NO_KEYRING_ACCOUNT), "password");
    let old = Legacy { app: "shale-mail", server: "x-keep", user: "password" };
    assert!(backend::store(old.app, old.server, old.user, "kept"));
    assert_eq!(get(&n, Some(old)).as_ref().map(|s| s.expose()), Some("kept"), "still read");
    assert!(!put(&n, Some(old), "new"), "the refused store says so");
    assert_eq!(backend::lookup(old.app, old.server, old.user).as_ref().map(|s| s.expose()), Some("kept"), "and the old entry is not touched");
    backend::clear(old.app, old.server, old.user);
}
