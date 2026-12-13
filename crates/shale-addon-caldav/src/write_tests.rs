//! `put` and `delete` on the fake host (CAL-004, CAL-016, CAL-020, EXT-084, EXT-192, EXT-197, EXT-198): every answer of the protocol, the check
//! before a write that has no version, and the lost answer of a `PUT` settled both ways. The cases of `dav.rs` and `dav_status_tests.rs`
//! that are writes, rewritten on the pretend server.

use super::*;
use crate::fake_host::FakeHost;
use crate::fake_server::{ics, Reply, SERVER};
use crate::http::Dav;
use shale_dav::resource_name;

const CAL: &str = "/calendars/ada/work/";
const DAY: &str = "20261113";
const LOST: &str = "the connection broke while the answer was coming in";

fn dav() -> Dav {
    Dav::new("acct")
}

fn collection() -> String {
    format!("{SERVER}{CAL}")
}

fn url(name: &str) -> String {
    format!("{SERVER}{CAL}{name}")
}

fn host() -> FakeHost {
    FakeHost::with_calendar()
}

fn event(summary: &str) -> String {
    ics("ev1", summary, DAY)
}

fn put_new(text: &str) -> PutParams {
    PutParams { collection: collection(), id: None, payload: Payload::Icalendar(text.into()), expected_version: None, before: None }
}

fn put_in_place(name: &str, text: &str, version: Option<&str>, before: Option<&str>) -> PutParams {
    PutParams { collection: collection(), id: Some(url(name)), payload: Payload::Icalendar(text.into()), expected_version: version.map(str::to_string), before: before.map(str::to_string) }
}

fn delete_params(name: &str, version: Option<&str>, before: Option<&str>) -> DeleteParams {
    DeleteParams { collection: collection(), id: url(name), expected_version: version.map(str::to_string), before: before.map(str::to_string) }
}

fn header(host: &FakeHost, request: usize, name: &str) -> Option<String> {
    host.sent()[request].headers.iter().find(|h| h.name.eq_ignore_ascii_case(name)).map(|h| h.value.clone())
}

fn done(id: &str, version: Option<&str>) -> WriteResult {
    WriteResult::Done { id: id.into(), version: version.map(str::to_string) }
}

// spec: CAL-004, CAL-005, EXT-192
#[test]
fn a_new_event_is_created_with_if_none_match_in_a_file_named_from_its_uid_and_done_has_its_version() {
    let mut host = host();
    let text = ics("ev/1", "Lunch", DAY);
    let result = put(&dav(), &mut host, &put_new(&text)).unwrap();
    let name = resource_name("ev/1", "ics");
    assert!(!name.contains('/'));
    assert_eq!(result, done(&url(&name), Some("\"e1\"")), "the new version tag is the result");
    assert_eq!(host.requests(), [format!("PUT {CAL}{name}")]);
    assert_eq!((header(&host, 0, "If-None-Match").as_deref(), header(&host, 0, "If-Match")), (Some("*"), None));
    assert_eq!(header(&host, 0, "Content-Type").as_deref(), Some("text/calendar; charset=utf-8"));
    assert_eq!(host.dav().text_of(CAL, &name).as_deref(), Some(text.as_str()));
}

// spec: CAL-020, EXT-192
#[test]
fn a_new_event_whose_file_is_taken_is_a_conflict_exists_and_nothing_is_changed() {
    let mut host = host();
    assert!(matches!(put(&dav(), &mut host, &put_new(&event("A"))).unwrap(), WriteResult::Done { .. }));
    let again = put(&dav(), &mut host, &put_new(&event("B"))).unwrap();
    assert_eq!(again, WriteResult::Conflict { kind: ConflictKind::Exists, current_version: None });
    assert!(host.dav().text_of(CAL, "ev1.ics").unwrap().contains("SUMMARY:A"));
}

// spec: CAL-004, EXT-192
#[test]
fn a_change_names_the_version_it_expects_and_the_result_has_the_new_one() {
    let mut host = host();
    host.dav().write(CAL, "a.ics", &event("Lunch"));
    let result = put(&dav(), &mut host, &put_in_place("a.ics", &event("Lunch at noon"), Some("\"e1\""), None)).unwrap();
    assert_eq!(result, done(&url("a.ics"), Some("\"e2\"")));
    assert_eq!(host.requests(), [format!("PUT {CAL}a.ics")], "with a version nothing is read first");
    assert_eq!((header(&host, 0, "If-Match").as_deref(), header(&host, 0, "If-None-Match")), (Some("\"e1\""), None));
    assert!(host.dav().text_of(CAL, "a.ics").unwrap().contains("Lunch at noon"));
}

// spec: CAL-004, CAL-020, EXT-192
#[test]
fn a_change_of_an_event_that_was_changed_meanwhile_is_a_conflict_changed_with_the_version_now() {
    let mut host = host();
    host.dav().write(CAL, "a.ics", &event("Lunch"));
    host.dav().write(CAL, "a.ics", &event("Brunch"));
    let result = put(&dav(), &mut host, &put_in_place("a.ics", &event("Lunch at noon"), Some("\"e1\""), None)).unwrap();
    assert_eq!(result, WriteResult::Conflict { kind: ConflictKind::Changed, current_version: Some("\"e2\"".into()) });
    assert_eq!(host.requests(), [format!("PUT {CAL}a.ics"), format!("PROPFIND {CAL}a.ics")], "the version now is asked once");
    assert!(host.dav().text_of(CAL, "a.ics").unwrap().contains("Brunch"), "the other change is kept");
}

// spec: CAL-020, EXT-192
#[test]
fn a_server_that_says_no_is_a_refusal_in_words() {
    for (status, words) in [(401, "refused the user name or password"), (403, "you don't have permission"), (405, "read-only"), (501, "read-only"), (415, "doesn't accept events"), (507, "no space left"), (500, "status 500")] {
        let mut host = host();
        host.dav().script("PUT", "", Reply::Status(status, Vec::new(), String::new()));
        let WriteResult::Refused { reason } = put(&dav(), &mut host, &put_new(&event("A"))).unwrap() else { panic!("{status}") };
        assert!(reason.contains(words), "{status}: {reason}");
        assert_eq!(host.sent().len(), 1, "{status}: a refused write is not sent again");
    }
    // a calendar the server holds read-only
    let mut host = host();
    host.dav().calendar(CAL).read_only = true;
    host.dav().write(CAL, "a.ics", &event("Lunch"));
    let WriteResult::Refused { reason } = put(&dav(), &mut host, &put_in_place("a.ics", &event("X"), Some("\"e1\""), None)).unwrap() else { panic!("read-only") };
    assert!(reason.contains("permission"), "{reason}");
}

// spec: CAL-016, EXT-192
#[test]
fn without_a_version_the_event_is_read_and_compared_and_saved_with_the_version_just_read() {
    let mut host = host();
    let before = event("Lunch");
    host.dav().write(CAL, "a.ics", &before);
    let result = put(&dav(), &mut host, &put_in_place("a.ics", &event("Lunch at noon"), None, Some(&before))).unwrap();
    assert_eq!(result, done(&url("a.ics"), Some("\"e2\"")));
    assert_eq!(host.requests(), [format!("PROPFIND {CAL}a.ics"), format!("GET {CAL}a.ics"), format!("PUT {CAL}a.ics")]);
    assert_eq!(header(&host, 2, "If-Match").as_deref(), Some("\"e1\""), "the version that the check saw");
    // a server that sends no versions at all: the event is checked and saved without a condition
    let mut host = FakeHost::with_calendar();
    host.dav().no_etags = true;
    host.dav().write(CAL, "a.ics", &before);
    let result = put(&dav(), &mut host, &put_in_place("a.ics", &event("Lunch at noon"), None, Some(&before))).unwrap();
    assert_eq!(result, done(&url("a.ics"), None));
    assert_eq!(header(&host, 2, "If-Match"), None);
    assert!(host.dav().text_of(CAL, "a.ics").unwrap().contains("Lunch at noon"));
}

// spec: CAL-016, EXT-192
#[test]
fn without_a_version_an_event_that_differs_or_is_gone_stops_the_write_before_anything_is_sent() {
    let before = event("Lunch");
    let mut host = host();
    host.dav().write(CAL, "a.ics", &event("Brunch"));
    let result = put(&dav(), &mut host, &put_in_place("a.ics", &event("Lunch at noon"), None, Some(&before))).unwrap();
    assert_eq!(result, WriteResult::Conflict { kind: ConflictKind::Changed, current_version: Some("\"e1\"".into()) });
    assert!(host.requests().iter().all(|r| !r.starts_with("PUT")), "{:?}", host.requests());
    // gone from the server
    let mut host = FakeHost::with_calendar();
    let result = put(&dav(), &mut host, &put_in_place("a.ics", &event("Lunch at noon"), None, Some(&before))).unwrap();
    assert_eq!(result, WriteResult::Conflict { kind: ConflictKind::Gone, current_version: None });
    assert!(host.requests().iter().all(|r| !r.starts_with("PUT")));
    // the server answers the check with something else
    let mut host = FakeHost::with_calendar();
    host.dav().write(CAL, "a.ics", &before);
    host.dav().script("GET", "", Reply::Status(500, Vec::new(), String::new()));
    let WriteResult::Refused { reason } = put(&dav(), &mut host, &put_in_place("a.ics", &event("X"), None, Some(&before))).unwrap() else { panic!("a refusal") };
    assert!(reason.contains("could not check the event on the server first") && reason.contains("500"), "{reason}");
    // no version and no copy of what was read: nothing can be checked, so nothing is written
    let mut host = FakeHost::with_calendar();
    host.dav().write(CAL, "a.ics", &before);
    let WriteResult::Refused { reason } = put(&dav(), &mut host, &put_in_place("a.ics", &event("X"), None, None)).unwrap() else { panic!("a refusal") };
    assert!(reason.contains("cannot check"), "{reason}");
    assert!(host.sent().is_empty());
}

// spec: SEC-051, CAL-004, SEC-004
#[test]
fn an_event_on_another_server_is_never_contacted() {
    let mut host = host();
    let mut p = put_in_place("a.ics", &event("X"), Some("\"e1\""), None);
    p.id = Some("https://evil.example/x.ics".into());
    let WriteResult::Refused { reason } = put(&dav(), &mut host, &p).unwrap() else { panic!("a refusal") };
    assert!(reason.contains("different server"), "{reason}");
    let d = DeleteParams { collection: collection(), id: "https://evil.example/x.ics".into(), expected_version: None, before: None };
    let WriteResult::Refused { reason } = delete(&dav(), &mut host, &d).unwrap() else { panic!("a refusal") };
    assert!(reason.contains("different server"), "{reason}");
    assert!(host.sent().is_empty());
}

// spec: CAL-004
#[test]
fn an_item_without_an_event_is_nothing_to_save() {
    let mut host = host();
    let empty = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nEND:VCALENDAR\r\n";
    assert_eq!(put(&dav(), &mut host, &put_new(empty)).unwrap(), WriteResult::Refused { reason: "nothing to save".into() });
    let vcard = PutParams { payload: Payload::Vcard("BEGIN:VCARD\r\nEND:VCARD\r\n".into()), ..put_new(&event("A")) };
    assert_eq!(put(&dav(), &mut host, &vcard).unwrap(), WriteResult::Refused { reason: "nothing to save".into() });
    assert!(host.sent().is_empty());
}

// spec: EXT-084, EXT-192
#[test]
fn a_change_whose_answer_was_lost_after_it_was_saved_is_done_and_never_a_false_conflict() {
    let mut host = host();
    host.dav().write(CAL, "a.ics", &event("Lunch"));
    host.dav().script("PUT", "", Reply::Lost(LOST.into()));
    let result = put(&dav(), &mut host, &put_in_place("a.ics", &event("Lunch at noon"), Some("\"e1\""), None)).unwrap();
    assert_eq!(result, done(&url("a.ics"), Some("\"e2\"")), "the event on the server is what was sent: it was done");
    assert_eq!(host.requests(), [format!("PUT {CAL}a.ics"), format!("GET {CAL}a.ics")], "read, not sent again");
}

// spec: EXT-084, EXT-192
#[test]
fn a_change_whose_answer_was_lost_before_it_was_saved_is_sent_once_more() {
    let mut host = host();
    host.dav().write(CAL, "a.ics", &event("Lunch"));
    host.dav().script("PUT", "", Reply::Fail(LOST.into()));
    let result = put(&dav(), &mut host, &put_in_place("a.ics", &event("Lunch at noon"), Some("\"e1\""), None)).unwrap();
    assert_eq!(result, done(&url("a.ics"), Some("\"e2\"")));
    assert_eq!(host.requests(), [format!("PUT {CAL}a.ics"), format!("GET {CAL}a.ics"), format!("PUT {CAL}a.ics")]);
}

// spec: EXT-084, EXT-192
#[test]
fn a_change_whose_answer_was_lost_while_somebody_else_changed_the_event_is_unsure_and_not_a_conflict_or_a_success() {
    let mut host = host();
    host.dav().write(CAL, "a.ics", &event("Lunch"));
    host.dav().write(CAL, "a.ics", &event("Brunch"));
    host.dav().script("PUT", "", Reply::Fail(LOST.into()));
    let result = put(&dav(), &mut host, &put_in_place("a.ics", &event("Lunch at noon"), Some("\"e1\""), None)).unwrap();
    assert_eq!(result, WriteResult::Unsure { reason: LOST.into() });
    assert_eq!(host.requests().len(), 2, "one PUT and one GET: no second PUT: {:?}", host.requests());
    assert!(host.dav().text_of(CAL, "a.ics").unwrap().contains("Brunch"));
}

// spec: EXT-084, EXT-192
#[test]
fn a_new_event_whose_answer_was_lost_is_found_or_sent_once_more() {
    // saved: the event is there with the UID that was sent
    let mut host = host();
    host.dav().script("PUT", "", Reply::Lost(LOST.into()));
    let result = put(&dav(), &mut host, &put_new(&event("A"))).unwrap();
    assert_eq!(result, done(&url("ev1.ics"), Some("\"e1\"")));
    assert_eq!(host.requests().len(), 2);
    // not saved: nothing is there, it is sent once more
    let mut host = FakeHost::with_calendar();
    host.dav().script("PUT", "", Reply::Fail(LOST.into()));
    let result = put(&dav(), &mut host, &put_new(&event("A"))).unwrap();
    assert_eq!(result, done(&url("ev1.ics"), Some("\"e1\"")));
    assert_eq!(host.requests().len(), 3);
    // something else is at the address: not ours
    let mut host = FakeHost::with_calendar();
    host.dav().write(CAL, "ev1.ics", &ics("another", "Other", DAY));
    host.dav().script("PUT", "", Reply::Fail(LOST.into()));
    assert_eq!(put(&dav(), &mut host, &put_new(&event("A"))).unwrap(), WriteResult::Unsure { reason: LOST.into() });
}

// spec: EXT-084, EXT-192
#[test]
fn a_connection_lost_again_or_a_read_that_fails_while_settling_is_unsure_and_never_a_loop() {
    let mut host = host();
    host.dav().script("PUT", "", Reply::Fail(LOST.into()));
    host.dav().script("PUT", "", Reply::Fail(LOST.into()));
    assert_eq!(put(&dav(), &mut host, &put_new(&event("A"))).unwrap(), WriteResult::Unsure { reason: LOST.into() });
    assert_eq!(host.requests().len(), 3, "PUT, GET, PUT and no more: {:?}", host.requests());
    let mut host = FakeHost::with_calendar();
    host.dav().write(CAL, "a.ics", &event("Lunch"));
    host.dav().script("PUT", "", Reply::Fail(LOST.into()));
    host.dav().script("GET", "", Reply::Fail("the server took too long to answer".into()));
    let result = put(&dav(), &mut host, &put_in_place("a.ics", &event("X"), Some("\"e1\""), None)).unwrap();
    assert_eq!(result, WriteResult::Unsure { reason: LOST.into() });
    assert_eq!(host.requests().len(), 2);
}

// spec: EXT-084
#[test]
fn a_write_without_a_condition_whose_answer_was_lost_is_unsure_and_sent_only_once() {
    let before = event("Lunch");
    let mut host = host();
    host.dav().no_etags = true;
    host.dav().write(CAL, "a.ics", &before);
    host.dav().script("PUT", "", Reply::Fail(LOST.into()));
    let result = put(&dav(), &mut host, &put_in_place("a.ics", &event("X"), None, Some(&before))).unwrap();
    assert_eq!(result, WriteResult::Unsure { reason: LOST.into() });
    assert_eq!(host.requests().iter().filter(|r| r.starts_with("PUT")).count(), 1, "never a blind second PUT: {:?}", host.requests());
}

// spec: CAL-030, EXT-084
#[test]
fn a_write_that_could_not_be_sent_at_all_is_an_error_in_the_words_of_the_host() {
    let mut host = host();
    host.dav().script("PUT", "", Reply::Fail("could not connect to the server — it is down, the address or port is wrong, or a firewall is in the way".into()));
    let err = put(&dav(), &mut host, &put_new(&event("A"))).unwrap_err();
    assert!(err.contains("could not connect"), "{err}");
    assert_eq!(host.sent().len(), 1, "not lost, so nothing to settle");
}

// spec: CAL-004, EXT-192, CAL-011, CAL-020
#[test]
fn a_delete_names_the_version_and_an_event_that_is_already_gone_counts_as_removed() {
    let mut host = host();
    host.dav().write(CAL, "a.ics", &event("Lunch"));
    assert_eq!(delete(&dav(), &mut host, &delete_params("a.ics", Some("\"e1\""), None)).unwrap(), done(&url("a.ics"), None));
    assert_eq!(host.requests(), [format!("DELETE {CAL}a.ics")], "with a version there is no extra read");
    assert_eq!(header(&host, 0, "If-Match").as_deref(), Some("\"e1\""));
    assert_eq!(host.dav().text_of(CAL, "a.ics"), None);
    // gone already
    assert_eq!(delete(&dav(), &mut host, &delete_params("a.ics", Some("\"e1\""), None)).unwrap(), done(&url("a.ics"), None));
    // changed meanwhile
    host.dav().write(CAL, "b.ics", &event("Lunch"));
    host.dav().write(CAL, "b.ics", &event("Brunch"));
    let result = delete(&dav(), &mut host, &delete_params("b.ics", Some("\"e2\""), None)).unwrap();
    assert_eq!(result, WriteResult::Conflict { kind: ConflictKind::Changed, current_version: None });
    assert!(host.dav().text_of(CAL, "b.ics").is_some(), "the changed event is still there");
}

// spec: CAL-016, CAL-020
#[test]
fn a_delete_without_a_version_reads_first_and_names_what_went_wrong() {
    let before = event("Lunch");
    let mut host = host();
    host.dav().no_etags = true;
    host.dav().write(CAL, "a.ics", &before);
    assert_eq!(delete(&dav(), &mut host, &delete_params("a.ics", None, Some(&before))).unwrap(), done(&url("a.ics"), None));
    assert_eq!(host.requests(), [format!("GET {CAL}a.ics"), format!("DELETE {CAL}a.ics")]);
    assert_eq!(header(&host, 1, "If-Match"), None);
    // changed: no DELETE
    let mut host = FakeHost::with_calendar();
    host.dav().write(CAL, "a.ics", &event("Brunch"));
    assert_eq!(delete(&dav(), &mut host, &delete_params("a.ics", None, Some(&before))).unwrap(), WriteResult::Conflict { kind: ConflictKind::Changed, current_version: None });
    assert_eq!(host.requests(), [format!("GET {CAL}a.ics")]);
    // gone: nothing to delete
    let mut host = FakeHost::with_calendar();
    assert_eq!(delete(&dav(), &mut host, &delete_params("a.ics", None, Some(&before))).unwrap(), done(&url("a.ics"), None));
    assert_eq!(host.requests(), [format!("GET {CAL}a.ics")]);
    // no copy of what was read
    let mut host = FakeHost::with_calendar();
    let WriteResult::Refused { reason } = delete(&dav(), &mut host, &delete_params("a.ics", None, None)).unwrap() else { panic!("a refusal") };
    assert!(reason.contains("cannot check"), "{reason}");
    assert!(host.sent().is_empty());
    // the read of the check is refused
    let mut host = FakeHost::with_calendar();
    host.dav().script("GET", "", Reply::Status(401, Vec::new(), String::new()));
    let WriteResult::Refused { reason } = delete(&dav(), &mut host, &delete_params("a.ics", None, Some(&before))).unwrap() else { panic!("a refusal") };
    assert!(reason.contains("refused the user name or password"), "{reason}");
}

// spec: CAL-020
#[test]
fn a_delete_the_server_refuses_is_a_refusal_in_words_and_a_lost_one_is_unsure() {
    for (status, words) in [(403, "you don't have permission"), (405, "read-only"), (500, "status 500"), (401, "refused the user name or password")] {
        let mut host = host();
        host.dav().write(CAL, "a.ics", &event("Lunch"));
        host.dav().script("DELETE", "", Reply::Status(status, Vec::new(), String::new()));
        let WriteResult::Refused { reason } = delete(&dav(), &mut host, &delete_params("a.ics", Some("\"e1\""), None)).unwrap() else { panic!("{status}") };
        assert!(reason.contains(words), "{status}: {reason}");
    }
    // the host has sent a DELETE twice already when it is lost: it may or may not be done
    let mut host = host();
    host.dav().write(CAL, "a.ics", &event("Lunch"));
    host.dav().script("DELETE", "", Reply::Fail(LOST.into()));
    assert_eq!(delete(&dav(), &mut host, &delete_params("a.ics", Some("\"e1\""), None)).unwrap(), WriteResult::Unsure { reason: LOST.into() });
    assert_eq!(host.requests().len(), 1, "the add-on does not repeat it: the host did");
    // a read-only calendar
    let mut host = FakeHost::with_calendar();
    host.dav().write(CAL, "a.ics", &event("Lunch"));
    host.dav().calendar(CAL).read_only = true;
    let WriteResult::Refused { reason } = delete(&dav(), &mut host, &delete_params("a.ics", Some("\"e1\""), None)).unwrap() else { panic!("read-only") };
    assert!(reason.contains("permission"), "{reason}");
    // no answer at all
    let mut host = FakeHost::with_calendar();
    host.dav().script("DELETE", "", Reply::Fail("the server took too long to answer".into()));
    assert!(delete(&dav(), &mut host, &delete_params("a.ics", Some("\"e1\""), None)).unwrap_err().contains("too long"));
}

// spec: CAL-016
#[test]
fn two_texts_that_say_the_same_compare_equal_whatever_the_server_made_of_the_lines() {
    let a = ics("u", "S", DAY);
    let b = a.replace("\r\n", "\n").replace("PRODID:-//fake//EN", "PRODID:-//other//EN");
    assert_eq!(written_form(&a), written_form(&b));
    assert_ne!(written_form(&a), written_form(&a.replace("SUMMARY:S", "SUMMARY:T")));
    let two = format!("{a}{}", ics("v", "V", DAY));
    assert_eq!(written_form(&two).iter().map(|e| e.uid.as_str()).collect::<Vec<_>>(), ["u", "v"], "sorted by UID");
}
