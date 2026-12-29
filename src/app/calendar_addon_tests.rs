//! The event editor's entry for a prefilled event (EXT-195, #1214) and the logins of the calendars of add-ons (EXT-194, CAL-047): the editor opens on the
//! calendar list of the store, so it works while the add-on of a calendar is off.

use super::tests::test_app;
use super::*;
use crate::calendar::ics::Event;
use crate::calendar::store::{CalendarSource, SourceKind, DEFAULT_SYNC_MINUTES};

const START: i64 = 1_800_000_000;

fn addon_calendar(id: &str, account: &str) -> CalendarSource {
    CalendarSource {
        id: id.into(),
        name: format!("Team {id}"),
        color: "#336699".into(),
        enabled: true,
        sync_minutes: DEFAULT_SYNC_MINUTES,
        kind: SourceKind::Addon { addon: "caldav".into(), account: account.into(), collection: "https://dav.ext195.example/cal/".into() },
    }
}

fn with_calendars(tag: &str) -> (ShaleApp, CalendarSource, CalendarSource) {
    let (mut app, vault) = test_app(&format!("newev195-{tag}"));
    let dir = vault.join("calendars");
    std::fs::create_dir_all(&dir).unwrap();
    app.calendar.local_dir = dir;
    let local = app.calendar.new_local_source("Home", &[]);
    let remote = addon_calendar("remote", "acct");
    app.cfg.calendars = vec![local.clone(), remote.clone()];
    app.calendar.set_sources(app.cfg.calendars.clone());
    (app, local, remote)
}

// spec: EXT-195
#[test]
fn ext_195_the_event_editor_opens_on_a_prefilled_event_in_the_chosen_calendar_as_a_new_event() {
    let (mut app, local, remote) = with_calendars("open");
    let prefill = Event {
        uid: "from-a-note".into(),
        summary: "Plan the trip".into(),
        location: "Room 4".into(),
        description: "From the note".into(),
        start: START,
        end: START + 5400,
        href: Some("old.ics".into()),
        etag: Some("\"v1\"".into()),
        ..Default::default()
    };
    // the calendar that is named, by id or by name, when it is shown and can be written
    assert!(app.open_new_event(&prefill, Some(&remote.id)));
    let d = app.modal.as_ref().and_then(Modal::as_event).expect("the editor is open");
    assert_eq!((d.calendar.as_str(), d.title.as_str(), d.location.as_str(), d.description.as_str()), (remote.id.as_str(), "Plan the trip", "Room 4", "From the note"));
    assert!(d.original.is_none(), "it is a new event: no address and no version of another one");
    assert_eq!((d.start_date.is_empty(), d.end_time.is_empty()), (false, false));
    app.modal = None;
    assert!(app.open_new_event(&prefill, Some("home")));
    assert_eq!(app.modal.as_ref().and_then(Modal::as_event).unwrap().calendar, local.id, "a name is found without regard to case");
    // a calendar that cannot be written is not the choice: the first that is shown is
    app.calendar.read_only.insert(remote.id.clone());
    app.modal = None;
    assert!(app.open_new_event(&prefill, Some(&remote.id)));
    assert_eq!(app.modal.as_ref().and_then(Modal::as_event).unwrap().calendar, local.id);
    // no calendar at all: the calendar settings open, nothing else
    app.modal = None;
    app.cfg.calendars.clear();
    app.calendar.set_sources(Vec::new());
    assert!(!app.open_new_event(&prefill, None));
    assert!(app.modal.as_ref().and_then(Modal::as_event).is_none() && app.modal.is_some(), "the settings of the calendars are open");
}

// spec: EXT-194, CAL-047
#[test]
fn ext_194_the_own_addresses_of_a_calendar_of_an_add_on_are_those_of_the_account_of_its_login() {
    let (mut app, _local, remote) = with_calendars("logins");
    let mut account = crate::extension::accounts::Account::new(&Default::default());
    account.id = "acct".into();
    account.values.insert("login".into(), serde_json::json!("ext194"));
    crate::extension::accounts::model::upsert(&mut app.cfg.addons, "caldav", account);
    app.cfg.logins = vec![crate::logins::Login { id: "ext194".into(), name: "Work".into(), url: "https://dav.ext195.example/".into(), user: "ada@example.com".into() }];
    assert_eq!(app.calendar.server_login(&remote), None, "not told yet");
    app.calendar_logins_tick();
    assert_eq!(app.calendar.server_login(&remote), Some(("https://dav.ext195.example".to_string(), "ada@example.com".to_string())));
    let own = crate::calendar::meeting::own_addresses(&app.calendar, &remote);
    assert_eq!(own, ["ada@example.com"], "the user name that is an address is the person's own (CAL-047)");
}

// spec: EXT-199, EXT-187, CAL-032
#[test]
fn ext_199_leaving_the_calendar_settings_for_an_add_on_keeps_what_the_dialog_held() {
    use crate::calendar::dialog::{CalDialogAction, CalendarDialog};
    for action in [CalDialogAction::OpenAddon("caldav".into()), CalDialogAction::AddAccount("caldav".into())] {
        let (mut app, _vault) = test_app("keep199");
        let kept = app.calendar.new_local_source("Added in the dialog", &[]);
        let mut d = CalendarDialog::new(vec![kept.clone()], true);
        d.week_monday = false;
        assert!(app.cfg.calendars.is_empty());
        assert!(app.calendar_dialog_action(&mut d, action), "the dialog closes");
        assert_eq!(app.cfg.calendars, vec![kept.clone()], "the list of the dialog is kept, as with Done");
        assert!(!app.cfg.calendar.week_starts_monday);
        assert_eq!(app.calendar.sources, vec![kept]);
        assert!(matches!(app.modal, Some(Modal::Settings { .. })), "the settings of the add-ons are open");
    }
}
