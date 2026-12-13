//! The automatic move of an install with CalDAV calendars to the add-on (EXT-196): the accounts, the login, the keyring entry, the marker, the second run, the
//! half-done run and the identity of the calendars. Every test has hosts of its own (the pretend keyring is one per process, DEV-052).

use super::migrate_caldav::{is_done, run_config, ID};
use crate::calendar::store::{CalendarSource, SourceKind};
use crate::config::Config;
use crate::extension::accounts::model;
use crate::secrets::{pretend_no_keyring, raw_lookup_for_test, raw_store_for_test};
use serde_json::json;

fn dav(id: &str, name: &str, url: &str, user: &str, password: &str) -> CalendarSource {
    CalendarSource { id: id.into(), name: name.into(), color: "#112233".into(), enabled: true, sync_minutes: 7, kind: SourceKind::Caldav { url: url.into(), username: user.into(), password: password.into() } }
}

fn local(id: &str) -> CalendarSource {
    CalendarSource { id: id.into(), name: "Home".into(), color: "#445566".into(), enabled: true, sync_minutes: 15, kind: SourceKind::Local { file: std::path::PathBuf::from("home.ics") } }
}

fn config(sources: Vec<CalendarSource>) -> Config {
    Config { calendars: sources, ..Config::default() }
}

// spec: EXT-196, EXT-194, EXT-049
#[test]
fn ext_196_two_sources_of_one_server_become_one_login_two_accounts_and_the_file_stays() {
    let (a, b) = ("https://dav.mig196a.example/cal/work/", "https://dav.mig196a.example/cal/home/");
    // the password of an older Shale: the old keyring entry of the server and user, and nothing in the settings
    assert!(raw_store_for_test("shale-caldav", "https://dav.mig196a.example:443", "ada", "pw-old"));
    let mut cfg = config(vec![dav("c1", "Work", a, "ada", ""), local("l1"), dav("c2", "Private", b, "ada", "")]);
    crate::secrets::load_passwords(&mut cfg.calendars);
    let report = run_config(&mut cfg, true);
    assert!(report.changed && report.problems.is_empty(), "{report:?}");
    // one login, with the password in the keyring under its id, and the old entry cleared after the read-back
    assert_eq!(cfg.logins.len(), 1, "{:?}", cfg.logins);
    let login = &cfg.logins[0];
    assert_eq!((login.url.as_str(), login.user.as_str()), ("https://dav.mig196a.example:443", "ada"));
    assert_eq!(crate::logins::secret(&login.id).map(|s| s.expose().to_string()).as_deref(), Some("pw-old"));
    assert!(raw_lookup_for_test("shale-caldav", "https://dav.mig196a.example:443", "ada").is_none(), "the old entry is cleared");
    // two accounts that keep the id, the name and the address of their calendars
    let accounts = model::read(&cfg.addons, ID);
    assert_eq!(accounts.iter().map(|a| a.id.as_str()).collect::<Vec<_>>(), ["c1", "c2"]);
    assert_eq!((accounts[0].name.as_str(), accounts[0].values["login"].clone(), accounts[0].values["address"].clone()), ("Work", json!(login.id), json!(a)));
    // the calendars keep their place, id, name, colour and interval; the file is as it was
    assert_eq!(cfg.calendars.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(), ["c1", "l1", "c2"], "the same order, so the alarm keys of the calendars do not change");
    assert!(matches!(&cfg.calendars[0].kind, SourceKind::Addon { addon, account, collection } if addon == "caldav" && account == "c1" && collection == a));
    assert_eq!((cfg.calendars[0].name.as_str(), cfg.calendars[0].color.as_str(), cfg.calendars[0].sync_minutes), ("Work", "#112233", 7));
    assert!(matches!(cfg.calendars[1].kind, SourceKind::Local { .. }));
    assert!(cfg.enabled_addons.contains(&ID.to_string()) && is_done(&cfg), "the add-on is on and the marker is set");
    // a second start does nothing
    let again = run_config(&mut cfg, true);
    assert!(!again.changed && again.problems.is_empty());
    assert_eq!((cfg.logins.len(), model::read(&cfg.addons, ID).len()), (1, 2));
    crate::logins::clear(&cfg.logins[0].id.clone());
}

// spec: EXT-196
#[test]
fn ext_196_without_the_add_on_nothing_moves_and_a_keyring_that_refuses_keeps_the_calendar_until_the_next_start() {
    let url = "https://dav.mig196b.example/cal/";
    let mut cfg = config(vec![dav("c1", "Work", url, "bob", "pw-b")]);
    assert!(!run_config(&mut cfg, false).changed, "the add-on is not installed: the calendars stay as they were and wait for it (the row says so)");
    assert!(matches!(cfg.calendars[0].kind, SourceKind::Caldav { .. }) && cfg.logins.is_empty());
    // the keyring refuses: the calendar, its password and its settings stay, the problem is told, no marker
    pretend_no_keyring(true);
    let first = run_config(&mut cfg, true);
    pretend_no_keyring(false);
    assert!(!first.changed && first.problems.len() == 1 && first.problems[0].contains("next start"), "{first:?}");
    assert!(matches!(&cfg.calendars[0].kind, SourceKind::Caldav { password, .. } if password.expose() == "pw-b"));
    assert!(cfg.logins.is_empty() && !is_done(&cfg) && model::read(&cfg.addons, ID).is_empty());
    // the next start finishes it
    let second = run_config(&mut cfg, true);
    assert!(second.changed && second.problems.is_empty(), "{second:?}");
    assert!(matches!(cfg.calendars[0].kind, SourceKind::Addon { .. }) && is_done(&cfg));
    assert_eq!(crate::logins::secret(&cfg.logins[0].id).map(|s| s.expose().to_string()).as_deref(), Some("pw-b"));
    crate::logins::clear(&cfg.logins[0].id.clone());
}

// spec: EXT-196
#[test]
fn ext_196_a_server_that_needs_no_login_gets_a_login_without_a_user_and_a_half_done_run_is_finished_without_a_second_login() {
    let (open, shared) = ("https://open.mig196c.example/cal/", "https://dav.mig196c.example/cal/");
    let mut cfg = config(vec![dav("c1", "Public", open, "", "")]);
    assert!(run_config(&mut cfg, true).problems.is_empty());
    assert_eq!((cfg.logins[0].user.as_str(), cfg.logins[0].name.as_str()), ("", "open.mig196c.example"));
    // a first run that stopped after the login and the account were made: the next one uses them
    let mut half = config(vec![dav("d1", "Work", shared, "eve", "pw-e")]);
    half.logins.push(crate::logins::Login { id: "made-before".into(), name: "dav.mig196c.example (eve)".into(), url: "https://dav.mig196c.example:443".into(), user: "eve".into() });
    model::upsert(
        &mut half.addons,
        ID,
        crate::extension::accounts::Account {
            id: "d1".into(),
            name: "Work".into(),
            url: String::new(),
            folder: String::new(),
            sync_on_start: false,
            sync_hours: 0,
            values: serde_json::Map::from_iter([("login".to_string(), json!("made-before"))]),
        },
    );
    assert!(run_config(&mut half, true).problems.is_empty());
    assert_eq!((half.logins.len(), model::read(&half.addons, ID).len()), (1, 1), "no second login or account");
    assert_eq!(model::read(&half.addons, ID)[0].values["login"], json!("made-before"), "the account that was made is as it was");
    assert!(matches!(half.calendars[0].kind, SourceKind::Addon { .. }) && is_done(&half));
    crate::logins::clear("made-before");
}
