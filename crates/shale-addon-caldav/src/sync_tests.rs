//! The sync of a calendar on the fake host (CAL-002, CAL-004, EXT-011, EXT-192, EXT-197, EXT-198): the window, the items with their versions,
//! the tags that spare a fetch, `sync-collection` and its fallback, and the batches.

use super::*;
use crate::fake_host::FakeHost;
use crate::fake_server::{ics, Reply, SERVER};
use shale_source_protocol::{Changes, Payload};

const CAL: &str = "/calendars/ada/work/";
const DAY: &str = "20261113";
/// 400 days after the start of 1970: the window is day 280 to day 800.
const NOW: i64 = 400 * 86_400 + 5;

fn dav() -> Dav {
    Dav::new("acct")
}

fn calendar() -> String {
    format!("{SERVER}{CAL}")
}

fn url(name: &str) -> String {
    format!("{SERVER}{CAL}{name}")
}

fn run(host: &mut FakeHost, token: Option<&str>, manual: bool) -> Result<Done, String> {
    let cal = calendar();
    sync_calendar(&dav(), host, &Run { account: "acct", calendar: &cal, token, manual, now: NOW })
}

fn holding(events: &[(&str, &str)]) -> FakeHost {
    let mut host = FakeHost::with_calendar();
    for (name, summary) in events {
        host.dav().write(CAL, name, &ics(name.trim_end_matches(".ics"), summary, DAY));
    }
    host.dav().forget();
    host
}

fn last_token(host: &FakeHost) -> String {
    host.changes.last().and_then(|c| c.new_token.clone()).expect("the last batch carries a token")
}

fn ids(c: &Changes) -> Vec<String> {
    let mut ids: Vec<String> = c.upserts.iter().map(|i| i.id.clone()).collect();
    ids.sort();
    ids
}

// spec: CAL-002
#[test]
fn the_window_is_four_months_back_to_thirteen_months_ahead() {
    assert_eq!(window(NOW), (280 * 86_400, 800 * 86_400));
    assert_eq!(window(NOW + 86_394), window(NOW), "the same day, the same window");
    assert_eq!((DAYS_BACK, DAYS_AHEAD), (120, 400));
    let mut host = holding(&[("a.ics", "A")]);
    run(&mut host, None, false).unwrap();
    assert_eq!(host.dav().ranges, [("19701008T000000Z".to_string(), "19720311T000000Z".to_string())], "the query asks for that window in UTC");
}

// spec: CAL-004, EXT-011, EXT-192
#[test]
fn a_first_sync_sends_every_event_of_the_window_as_an_item_with_its_version_after_a_reset() {
    let mut host = holding(&[("a.ics", "Lunch"), ("b.ics", "Dinner")]);
    let done = run(&mut host, None, false).unwrap();
    assert_eq!((done.upserts, done.deletes, done.unchanged), (2, 0, false));
    assert_eq!(host.changes.len(), 1);
    let c = &host.changes[0];
    assert_eq!((c.account.as_str(), c.collection.as_str(), c.reset), ("acct", calendar().as_str(), true));
    assert_eq!(ids(c), [url("a.ics"), url("b.ics")]);
    let a = c.upserts.iter().find(|i| i.id == url("a.ics")).unwrap();
    assert_eq!(a.family, Family::Icalendar);
    assert_eq!((a.envelope.title.as_str(), a.envelope.version.as_deref()), ("Lunch", Some("\"e1\"")));
    assert_eq!(a.collection, calendar());
    assert_eq!(a.envelope.times.start, Some(1_794_560_400_000), "UTC milliseconds: 2026-11-13 09:00");
    assert!(a.envelope.flags.is_empty());
    let Some(Payload::Icalendar(text)) = &a.payload else { panic!("the payload is the iCalendar text") };
    assert!(text.contains("UID:a\r\n") || text.contains("UID:a\n"), "{text}");
    assert_eq!(host.requests(), [format!("PROPFIND {CAL}"), format!("REPORT {CAL}")]);
}

// spec: CAL-002
#[test]
fn a_calendar_with_the_tags_of_the_last_sync_fetches_nothing() {
    let mut host = holding(&[("a.ics", "A")]);
    run(&mut host, None, false).unwrap();
    let token = last_token(&host);
    host.changes.clear();
    host.dav().forget();
    let done = run(&mut host, Some(&token), false).unwrap();
    assert!(done.unchanged);
    assert!(host.changes.is_empty(), "nothing is sent");
    assert_eq!(host.requests(), [format!("PROPFIND {CAL}")], "one small request for the tags");
    // a reload by hand fetches the window whatever the tags say
    let done = run(&mut host, Some(&token), true).unwrap();
    assert_eq!((done.unchanged, done.upserts), (false, 1));
    assert!(host.changes[0].reset);
}

// spec: CAL-002, EXT-011
#[test]
fn what_changed_since_the_sync_token_is_asked_for_and_the_removed_ones_are_named() {
    let mut host = holding(&[("a.ics", "A"), ("b.ics", "B")]);
    run(&mut host, None, false).unwrap();
    let token = last_token(&host);
    host.changes.clear();
    host.dav().write(CAL, "c.ics", &ics("c", "C", DAY));
    host.dav().write(CAL, "a.ics", &ics("a", "A changed", DAY));
    host.dav().remove(CAL, "b.ics");
    host.dav().forget();
    let done = run(&mut host, Some(&token), false).unwrap();
    assert_eq!((done.upserts, done.deletes), (2, 1));
    assert_eq!(host.changes.len(), 1);
    let c = &host.changes[0];
    assert!(!c.reset, "the host keeps what it has");
    assert_eq!(ids(c), [url("a.ics"), url("c.ics")]);
    assert_eq!(c.deletes, [url("b.ics")]);
    assert_eq!(c.upserts.iter().find(|i| i.id == url("a.ics")).unwrap().envelope.title, "A changed");
    assert_eq!(host.requests(), [format!("PROPFIND {CAL}"), format!("REPORT {CAL}"), format!("REPORT {CAL}")], "state, sync-collection, multiget");
    let bodies = host.dav().bodies.clone();
    assert!(bodies[1].contains("sync-collection") && bodies[2].contains("calendar-multiget"));
    assert!(bodies[2].contains(&format!("{CAL}a.ics")) && !bodies[2].contains(&format!("{CAL}b.ics")), "the removed one is not asked for");
    // the new token is the server's now: the next sync has nothing to do
    let again = last_token(&host);
    assert_ne!(again, token);
    host.dav().forget();
    assert!(run(&mut host, Some(&again), false).unwrap().unchanged);
}

// spec: CAL-002
#[test]
fn a_sync_token_the_server_refuses_is_a_whole_load_and_a_reset() {
    let mut host = holding(&[("a.ics", "A")]);
    let stale = Token { ctag: Some("old".into()), sync: Some("http://fake.example/sync/999".into()) }.encode();
    let done = run(&mut host, Some(&stale), false).unwrap();
    assert_eq!(done.upserts, 1);
    assert!(host.changes[0].reset, "the host drops what it held");
    assert_eq!(host.requests().len(), 3, "state, the refused sync-collection, the window: {:?}", host.requests());
    // a server that knows no sync-collection (501) is the same
    let mut host = holding(&[("a.ics", "A")]);
    let token = Token { ctag: Some("old".into()), sync: Some("http://fake.example/sync/1".into()) }.encode();
    host.dav().script("REPORT", "", Reply::Status(501, Vec::new(), String::new()));
    run(&mut host, Some(&token), false).unwrap();
    assert!(host.changes[0].reset);
    // a text that is no token is a first sync
    let mut host = holding(&[("a.ics", "A")]);
    run(&mut host, Some("garbage"), false).unwrap();
    assert!(host.changes[0].reset);
}

// spec: CAL-002, CAL-022
#[test]
fn a_server_with_only_a_ctag_loads_the_window_when_it_changes_and_one_with_no_tags_every_time() {
    let mut host = holding(&[("a.ics", "A")]);
    host.dav().calendar(CAL).no_sync = true;
    run(&mut host, None, false).unwrap();
    let token = Token::decode(&last_token(&host)).unwrap();
    assert_eq!((token.ctag.is_some(), token.sync.as_deref()), (true, None));
    host.dav().write(CAL, "b.ics", &ics("b", "B", DAY));
    host.changes.clear();
    let done = run(&mut host, Some(&token.encode()), false).unwrap();
    assert_eq!(done.upserts, 2);
    assert!(host.changes[0].reset);
    // no tags at all
    let mut host = holding(&[("a.ics", "A")]);
    {
        let mut dav = host.dav();
        let c = dav.calendar(CAL);
        (c.no_sync, c.no_ctag) = (true, true);
    }
    run(&mut host, None, false).unwrap();
    assert_eq!(host.changes[0].new_token, None, "there is nothing to remember");
    let done = run(&mut host, None, false).unwrap();
    assert!(!done.unchanged, "without tags every sync loads the window");
}

// spec: CAL-002
#[test]
fn a_state_request_that_fails_does_not_stop_the_load() {
    let mut host = holding(&[("a.ics", "A")]);
    host.dav().script("PROPFIND", "", Reply::Status(500, Vec::new(), String::new()));
    let done = run(&mut host, None, false).unwrap();
    assert_eq!(done.upserts, 1);
    assert_eq!(host.changes[0].new_token, None);
}

// spec: CAL-004, SEC-051, SEC-004
#[test]
fn an_event_whose_address_is_on_another_server_is_shown_with_no_version_and_flagged() {
    let mut host = holding(&[]);
    let data = |uid: &str| ics(uid, uid, DAY).replace("\r\n", "\n").replace('&', "&amp;").replace('<', "&lt;");
    let x = format!(
        r#"<d:multistatus xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav"><d:response><d:href>{CAL}a.ics</d:href><d:propstat><d:prop><d:getetag>"e1"</d:getetag><c:calendar-data>{}</c:calendar-data></d:prop></d:propstat></d:response><d:response><d:href>https://evil.example/b.ics</d:href><d:propstat><d:prop><d:getetag>"x"</d:getetag><c:calendar-data>{}</c:calendar-data></d:prop></d:propstat></d:response></d:multistatus>"#,
        data("a"),
        data("b")
    );
    host.dav().script("REPORT", "", Reply::Status(207, Vec::new(), x));
    run(&mut host, None, false).unwrap();
    let items = &host.changes[0].upserts;
    assert_eq!(items.len(), 2);
    let (a, b) = (&items[0], &items[1]);
    assert_eq!((a.id.as_str(), a.envelope.version.as_deref(), a.envelope.flags.len()), (url("a.ics").as_str(), Some("\"e1\""), 0));
    assert_eq!((b.id.as_str(), b.envelope.version.as_deref(), b.envelope.flags.as_slice()), ("https://evil.example/b.ics", None, ["read-only".to_string()].as_slice()));
}

// spec: CAL-002
#[test]
fn a_resource_without_an_event_and_one_without_an_address_are_left_out() {
    let mut host = holding(&[]);
    let todo = "BEGIN:VCALENDAR\nBEGIN:VTODO\nUID:t\nSUMMARY:Task\nEND:VTODO\nEND:VCALENDAR\n";
    let x = format!(
        r#"<d:multistatus xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav"><d:response><d:href>{CAL}t.ics</d:href><d:propstat><d:prop><d:getetag>"t"</d:getetag><c:calendar-data>{todo}</c:calendar-data></d:prop></d:propstat></d:response><d:response><d:href></d:href><d:propstat><d:prop><c:calendar-data>{}</c:calendar-data></d:prop></d:propstat></d:response></d:multistatus>"#,
        ics("n", "N", DAY).replace("\r\n", "\n")
    );
    host.dav().script("REPORT", "", Reply::Status(207, Vec::new(), x));
    let done = run(&mut host, None, false).unwrap();
    assert_eq!(done.upserts, 0);
    assert!(host.changes[0].upserts.is_empty() && host.changes[0].reset, "an empty calendar is still a reset: what the host held is gone");
}

// spec: EXT-011, EXT-192
#[test]
fn many_events_go_in_batches_with_the_reset_first_and_the_token_last() {
    let mut host = FakeHost::with_calendar();
    for n in 0..450 {
        host.dav().write(CAL, &format!("e{n}.ics"), &ics(&format!("e{n}"), "E", DAY));
    }
    let done = run(&mut host, None, false).unwrap();
    assert_eq!(done.upserts, 450);
    assert_eq!(host.changes.iter().map(|c| c.upserts.len()).collect::<Vec<_>>(), [400, 50]);
    assert_eq!(host.changes.iter().map(|c| c.reset).collect::<Vec<_>>(), [true, false], "only the first drops what the host held");
    assert_eq!(host.changes.iter().map(|c| c.new_token.is_some()).collect::<Vec<_>>(), [false, true], "a run that stops in between leaves the old token");
    // events that are big are split by their size, one that is too big for a line is counted and left out
    let mut host = FakeHost::with_calendar();
    let big = |uid: &str, n: usize| ics(uid, uid, DAY).replace("SUMMARY", &format!("DESCRIPTION:{}\r\nSUMMARY", "d".repeat(n)));
    for uid in ["a", "b", "c"] {
        host.dav().write(CAL, &format!("{uid}.ics"), &big(uid, 200_000));
    }
    host.dav().write(CAL, "huge.ics", &big("huge", 700_000));
    let done = run(&mut host, None, false).unwrap();
    assert_eq!((done.upserts, done.too_big), (3, 1));
    assert_eq!(host.changes.iter().map(|c| c.upserts.len()).collect::<Vec<_>>(), [2, 1]);
    for c in &host.changes {
        assert!(serde_json::to_string(c).unwrap().len() < shale_source_protocol::framing::MAX_LINE, "a batch fits a line");
    }
}

// spec: CAL-010, CAL-019
#[test]
fn a_server_that_fails_is_an_error_in_words_and_sends_nothing() {
    let mut host = holding(&[("a.ics", "A")]);
    host.dav().script("REPORT", "", Reply::Status(500, Vec::new(), String::new()));
    assert_eq!(run(&mut host, None, false).unwrap_err(), "the server answered with status 500");
    assert!(host.changes.is_empty());
    let mut host = holding(&[("a.ics", "A")]);
    host.dav().script("REPORT", "", Reply::Status(401, Vec::new(), String::new()));
    assert_eq!(run(&mut host, None, false).unwrap_err(), "the server refused the user name or password");
    let mut host = holding(&[("a.ics", "A")]);
    host.dav().script("REPORT", "", Reply::Fail("the server took too long to answer".into()));
    assert!(run(&mut host, None, false).unwrap_err().contains("too long"));
}

// spec: JOB-033
#[test]
fn a_cancelled_sync_stops_between_two_requests_and_sends_nothing() {
    let mut host = holding(&[("a.ics", "A")]);
    host.cancel_after = Some(("http/request".into(), 1));
    assert_eq!(run(&mut host, None, false).unwrap_err(), STOPPED);
    assert!(host.changes.is_empty());
    assert_eq!(host.sent().len(), 1, "the state request ran, the window was not asked");
    let mut host = holding(&[("a.ics", "A")]);
    host.cancelled = true;
    assert_eq!(run(&mut host, None, false).unwrap_err(), STOPPED);
    assert!(host.sent().is_empty());
}

// spec: EXT-011
#[test]
fn a_token_is_text_the_host_keeps_and_gives_back() {
    let t = Token { ctag: Some("c1".into()), sync: Some("http://s/1".into()) };
    assert_eq!(Token::decode(&t.encode()), Some(t));
    assert_eq!(Token::decode("{}"), Some(Token::default()));
    assert!(Token::default().is_empty());
    assert_eq!(Token::decode("ctag:1"), None);
}

// spec: CAL-004
#[test]
fn a_sync_of_a_calendar_names_a_server_that_asks_nothing_of_other_servers() {
    let mut host = holding(&[("a.ics", "A")]);
    run(&mut host, None, false).unwrap();
    assert!(host.sent().iter().all(|r| crate::http::same_server(&r.url, SERVER)));
}
