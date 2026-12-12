//! The description lines of a sink (EXT-150) end to end in process with the test sink: what the host sends, what it refuses meanwhile, how it cuts the
//! answer, and how the newest settings win over an answer that comes late. Waiting is a condition (a gate, a poll), never a time (DEV-130).

use super::describe::describe;
use super::describing::Describing;
use super::testkit::{decl, launcher as sink, values, Gate, Script, ADDON};
use crate::busy::{Busy, Cancel, Key};
use crate::ui_test_support::poll_until;
use serde_json::json;
use shale_source_protocol::DescribeSample;
use std::path::Path;
use std::sync::Arc;

fn sample() -> Option<DescribeSample> {
    Some(DescribeSample { key: "Work/Wiki/Infra/Note.md".into(), title: "Note".into() })
}

fn describes(script: Script) -> Script {
    Script { describes: true, ..script }
}

// spec: EXT-150, EXT-094
#[test]
fn ext_150_the_helper_gets_the_settings_a_secret_only_as_stored_and_the_sample_and_its_lines_come_back_cut() {
    let long = "x".repeat(300);
    let (launcher, seen) = sink(describes(Script { describe_lines: vec![long, "<b>bold</b>\u{7}".into(), "two".into(), "three".into()], ..Script::default() }));
    let mut typed = values("https://wiki.example");
    typed.insert("password".into(), json!("hunter2-typed"));
    let lines = describe(launcher, ADDON, &decl(), &typed, Path::new("Office"), sample(), &Cancel::default()).unwrap();
    assert_eq!(lines.len(), 3, "at most 3 lines: {lines:?}");
    assert_eq!(lines[0].chars().count(), 200);
    assert_eq!(lines[1], "bbold/b", "no control character and no markup: {lines:?}");
    let asked = seen.described.lock().unwrap().clone();
    assert_eq!(asked.len(), 1, "one request");
    assert_eq!((asked[0].sink.as_str(), asked[0].vault_name.as_str()), ("push", "Office"));
    assert_eq!(asked[0].sample, sample());
    assert_eq!(asked[0].settings["url"], "https://wiki.example");
    assert_eq!(asked[0].settings["password"], json!({"stored": false}), "a secret is answered only as stored or not");
    assert!(!serde_json::to_string(&asked[0]).unwrap().contains("hunter2-typed"));
}

// spec: EXT-150, EXT-135
#[test]
fn ext_150_http_request_during_describe_is_refused_and_the_lines_still_come_back() {
    let (launcher, seen) = sink(describes(Script { describe_lines: vec!["From the settings".into()], describe_http: Some("https://wiki.example/rest/".into()), ..Script::default() }));
    let lines = describe(launcher, ADDON, &decl(), &values("https://wiki.example"), Path::new("Office"), None, &Cancel::default()).unwrap();
    assert_eq!(lines, ["From the settings"]);
    let http = seen.http.lock().unwrap();
    assert_eq!(http.len(), 1, "the helper tried once");
    assert!(http[0].is_err(), "the host refuses http/request while describing: {:?}", http[0]);
}

// spec: EXT-150
#[test]
fn ext_150_a_helper_that_does_not_answer_the_method_gives_an_error_and_so_no_lines() {
    let (launcher, seen) = sink(Script::default());
    let why = describe(launcher, ADDON, &decl(), &values("https://wiki.example"), Path::new("Office"), None, &Cancel::default()).unwrap_err();
    assert!(why.contains("no method"), "{why}");
    assert!(seen.described.lock().unwrap().is_empty());
}

/// Starts the request for `seq` of `d` against a helper made from `script`, on `busy`; returns what the helper saw.
fn ask(busy: &Busy, d: &mut Describing, seq: u64, script: Script, typed: serde_json::Map<String, serde_json::Value>) -> Arc<super::testkit::Seen> {
    let (launcher, seen) = sink(script);
    let job = busy.spawn_cancellable_quiet(Key::new("test-describe").with("x"), "Describing", move |cancel| describe(launcher, ADDON, &decl(), &typed, Path::new("Office"), None, cancel), || {}).unwrap();
    d.begin(seq, job);
    seen
}

fn typed(space: &str) -> serde_json::Map<String, serde_json::Value> {
    let mut v = values("https://wiki.example");
    v.insert("space".into(), json!(space));
    v
}

// spec: EXT-150
#[test]
fn ext_150_one_request_is_in_flight_and_an_answer_for_settings_that_changed_meanwhile_is_dropped_and_asked_again() {
    let busy = Busy::default();
    let mut d = Describing::default();
    d.see("space A");
    let first = d.due().expect("the first settings are asked for");
    // the helper answers late: its first answer waits at the gate
    let gate = Arc::new(Gate::default());
    let one = ask(&busy, &mut d, first, describes(Script { describe_echo: Some("space"), hold_first_describe: Some(gate.clone()), ..Script::default() }), typed("A"));
    poll_until("the helper got the first request", || !one.described.lock().unwrap().is_empty());
    // the person types on: a newer sequence number, but still only the one request in flight
    d.see("space B");
    assert_eq!(d.due(), None, "at most one request in flight");
    assert!(d.poll(), "still waiting");
    gate.open();
    poll_until("the late answer arrives", || !d.poll());
    assert!(d.lines.is_empty(), "the answer for the old settings is dropped: {:?}", d.lines);
    let second = d.due().expect("the newest settings are asked for now");
    assert!(second > first);
    let two = ask(&busy, &mut d, second, describes(Script { describe_echo: Some("space"), ..Script::default() }), typed("B"));
    poll_until("the second answer", || !d.poll());
    assert_eq!(d.lines, ["space: B"], "the newest settings win");
    assert_eq!(d.due(), None, "nothing more to ask");
    // two requests in all, one for each state of the settings
    assert_eq!((one.described.lock().unwrap().len(), two.described.lock().unwrap().len()), (1, 1));
    assert_eq!(one.described.lock().unwrap()[0].settings["space"], "A");
    assert_eq!(two.described.lock().unwrap()[0].settings["space"], "B");
}

// spec: EXT-150
#[test]
fn ext_150_a_failed_request_leaves_no_lines_and_is_not_asked_again_until_the_settings_change() {
    let busy = Busy::default();
    let mut d = Describing::default();
    d.see("a");
    d.lines = vec!["left over".into()];
    let seq = d.due().unwrap();
    let seen = ask(&busy, &mut d, seq, Script::default(), typed("A"));
    poll_until("the answer", || !d.poll());
    assert!(d.lines.is_empty(), "no lines after a failure");
    assert_eq!(d.due(), None, "not asked again for the same settings");
    d.see("a");
    assert_eq!(d.due(), None, "the same settings are not a change");
    d.see("b");
    assert!(d.due().is_some(), "a change asks again");
    assert_eq!(seen.described.lock().unwrap().len(), 0);
}

// spec: EXT-150
#[test]
fn ext_150_a_request_that_could_not_be_started_gives_no_lines_and_no_new_try_for_the_same_settings() {
    let mut d = Describing::default();
    d.see("a");
    d.lines = vec!["left over".into()];
    let seq = d.due().unwrap();
    d.give_up(seq);
    assert!(d.lines.is_empty() && d.due().is_none());
    d.see("b");
    assert!(d.due().is_some());
}
