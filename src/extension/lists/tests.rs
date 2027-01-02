//! The source against a link that records the requests and answers as each test says (EXT-561 to EXT-569): no helper runs, nothing
//! waits, and the clock is the test's. The add-on is made up: its groups are crews and its entries have no amounts.

#![cfg(test)]

use super::*;
use crate::list_model::{State, Why};
use serde_json::json;
use shale_source_protocol::framing::RpcError;
use std::sync::mpsc::Sender;
use std::sync::Mutex;
use test_dir::TestDir;

const URL: &str = "https://pinboard.example.test";

type Reply = Sender<Result<Value, RpcError>>;

#[derive(Default)]
struct Recorder {
    sent: Mutex<Vec<(String, Value)>>,
    open: Mutex<Vec<Reply>>,
}

impl Link for Recorder {
    fn request(&self, method: &str, params: Value) -> Pending {
        let (reply, pending) = Pending::channel();
        self.sent.lock().unwrap().push((method.to_string(), params));
        self.open.lock().unwrap().push(reply);
        pending
    }
    fn generation(&self) -> u64 {
        1
    }
    fn allow_account(&self, _: &str) {}
}

struct Rig {
    link: Arc<Recorder>,
    lists: Lists,
    dir: TestDir,
    now: i64,
}

fn key() -> Key {
    Key { addon: "pinboard".into(), account: "a1".into() }
}

fn input(url: &str) -> AddonInput {
    let record = AccountRecord { name: "Home".into(), url: url.into(), ..Default::default() };
    let accounts = vec![AccountInput { id: "a1".into(), name: "Anna".into(), record }];
    AddonInput { id: "pinboard".into(), name: "Pinboard".into(), icon: "list".into(), refresh: 30, accounts, pack: None, installed: 0, write: None }
}

fn rig(tag: &str) -> Rig {
    let dir = TestDir::new(tag);
    Rig::in_folder(dir)
}

impl Rig {
    fn in_folder(dir: TestDir) -> Rig {
        let link = Arc::new(Recorder::default());
        let shared = link.clone();
        let mut lists = Lists::with_links(dir.path().to_path_buf(), Box::new(move |_| shared.clone() as Arc<dyn Link>));
        lists.configure(vec![input(URL)]);
        Rig { link, lists, dir, now: 1000 }
    }

    /// A frame that shows these lists.
    fn frame(&mut self, shown: &[&str]) {
        let shown: Vec<String> = shown.iter().map(|s| s.to_string()).collect();
        self.lists.in_view(&key(), &shown);
        self.lists.poll(self.now, &|_| true);
    }

    fn answer(&mut self, answer: Result<Value, RpcError>, shown: &[&str]) {
        let reply = self.link.open.lock().unwrap().pop().expect("a request is out");
        reply.send(answer).unwrap();
        self.frame(shown);
    }

    fn methods(&self) -> Vec<String> {
        self.link.sent.lock().unwrap().iter().map(|(m, _)| m.clone()).collect()
    }

    fn last(&self) -> Value {
        self.link.sent.lock().unwrap().last().unwrap().1.clone()
    }

    fn account(&self) -> Arc<Account> {
        self.lists.accounts("pinboard").remove(0)
    }

    /// The record, the overview with `ids` and the read of the shown ones, each list with one entry.
    fn round(&mut self, ids: &[&str], shown: &[&str]) {
        self.frame(shown);
        if self.methods().last().is_some_and(|m| m == "invoke") {
            self.answer(Ok(json!({})), shown);
        }
        self.answer(Ok(overview(ids)), shown);
        if !shown.is_empty() {
            let read: Vec<Value> = shown.iter().map(|id| content(id, "Bread")).collect();
            self.answer(Ok(json!({ "lists": read })), shown);
        }
    }
}

fn overview(ids: &[&str]) -> Value {
    let lists: Vec<Value> = ids.iter().map(|id| json!({"id": id, "name": format!("List {id}"), "url": format!("{URL}/l/{id}")})).collect();
    json!({"groups": [{"id": "g1", "name": "Crew Ben", "lists": lists}]})
}

fn content(id: &str, entry: &str) -> Value {
    json!({"id": id, "content": {"entries": [{"id": "e1", "name": entry, "state": "open"}]}})
}

fn entries(account: &Account) -> Vec<String> {
    account.groups.iter().flat_map(|g| &g.lists).flat_map(|l| l.content.iter()).flat_map(|c| c.entries.iter().map(|e| e.name.clone())).collect()
}

// spec: EXT-566
#[test]
fn ext_566_nothing_is_asked_at_the_start_or_with_nothing_in_view_and_one_request_is_out_at_a_time() {
    let mut r = rig("lists-quiet");
    r.lists.poll(r.now, &|_| true);
    assert!(r.methods().is_empty());
    r.frame(&[]);
    for _ in 0..3 {
        r.now += 40;
        r.frame(&[]);
    }
    assert_eq!(r.methods(), ["invoke"]);
}

// spec: EXT-566
#[test]
fn ext_566_a_list_in_view_is_read_again_after_the_interval_and_refresh_asks_at_once() {
    let mut r = rig("lists-interval");
    r.round(&["l1"], &["l1"]);
    let sent = r.methods().len();
    r.now += 29;
    r.frame(&["l1"]);
    assert_eq!(r.methods().len(), sent);
    r.now += 1;
    r.frame(&["l1"]);
    assert_eq!(r.methods().len(), sent + 1);
    r.answer(Ok(overview(&["l1"])), &["l1"]);
    r.answer(Ok(json!({"lists": [content("l1", "Bread")]})), &["l1"]);
    r.lists.refresh(&key());
    r.frame(&["l1"]);
    assert_eq!(r.methods().len(), sent + 3);
}

// spec: EXT-561
#[test]
fn ext_561_the_record_goes_first_and_a_helper_without_the_feature_is_not_asked() {
    let mut r = rig("lists-feature");
    r.frame(&["l1"]);
    assert_eq!(r.methods(), ["invoke"]);
    assert_eq!(r.last()["record"]["url"], URL);
    let reply = r.link.open.lock().unwrap().pop().unwrap();
    reply.send(Ok(json!({}))).unwrap();
    r.lists.in_view(&key(), &[]);
    r.lists.poll(r.now, &|_| false);
    assert_eq!(r.methods(), ["invoke"]);
    assert!(matches!(r.account().failed, Some(Why::TooOld)));
}

// spec: EXT-563
#[test]
fn ext_563_lists_are_read_twenty_at_a_time_and_an_answer_that_only_puts_off_ends_the_round() {
    let mut r = rig("lists-later");
    let ids: Vec<String> = (0..21).map(|i| format!("l{i:02}")).collect();
    let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
    r.frame(&ids);
    r.answer(Ok(json!({})), &ids);
    r.answer(Ok(overview(&ids)), &ids);
    assert_eq!(r.last()["lists"].as_array().unwrap().len(), 20);
    r.answer(Ok(json!({"lists": [], "later": ids[..20]})), &ids);
    assert_eq!(r.methods().len(), 3);
    assert!(r.account().groups[0].lists[0].failed.is_some());
}

// spec: EXT-568
#[test]
fn ext_568_a_bad_answer_keeps_the_last_state_and_names_are_cleaned() {
    let mut r = rig("lists-hostile");
    r.round(&["l1"], &["l1"]);
    r.lists.refresh(&key());
    r.frame(&["l1"]);
    let long = "x".repeat(201);
    r.answer(Ok(json!({"groups": [{"id": "g1", "name": long, "lists": []}]})), &["l1"]);
    assert!(r.account().failed.is_some());
    assert_eq!(entries(&r.account()), ["Bread"]);
    r.lists.refresh(&key());
    r.frame(&["l1"]);
    r.answer(Ok(json!({"groups": [{"id": "g1", "name": "Crew\u{202e}\nCarl", "lists": [{"id": "l1", "name": "a", "url": "https://elsewhere.example.test/x"}]}]})), &["l1"]);
    let account = r.account();
    assert_eq!(account.groups[0].name, "Crew Carl");
    assert_eq!(account.groups[0].lists[0].url, None);
}

// spec: EXT-564
#[test]
fn ext_564_an_unknown_state_is_never_taken_for_done() {
    let mut r = rig("lists-state");
    r.frame(&["l1"]);
    r.answer(Ok(json!({})), &["l1"]);
    r.answer(Ok(overview(&["l1"])), &["l1"]);
    let entry = json!({"id": "e1", "name": "Tent", "state": "lent"});
    r.answer(Ok(json!({"lists": [{"id": "l1", "content": {"entries": [entry]}}]})), &["l1"]);
    let account = r.account();
    assert!(matches!(account.groups[0].lists[0].content.as_ref().unwrap().entries[0].state, State::Unknown));
}

// spec: EXT-569
#[test]
fn ext_569_empty_failed_and_never_read_differ_and_gone_keeps_what_was_read() {
    let mut r = rig("lists-three");
    r.frame(&["l1", "l2"]);
    r.answer(Ok(json!({})), &["l1", "l2"]);
    r.answer(Ok(overview(&["l1", "l2", "l3"])), &["l1", "l2"]);
    r.answer(Ok(json!({"lists": [{"id": "l1", "content": {}}, {"id": "l2", "failed": {"reason": "forbidden"}}]})), &["l1", "l2"]);
    let lists = &r.account().groups[0].lists;
    assert!(lists[0].content.is_some() && lists[0].failed.is_none());
    assert!(lists[1].content.is_none() && matches!(lists[1].failed, Some(Why::Forbidden)));
    assert!(lists[2].content.is_none() && lists[2].failed.is_none());
    r.lists.refresh(&key());
    r.frame(&["l1"]);
    r.answer(Ok(overview(&["l1"])), &["l1"]);
    r.answer(Ok(json!({"lists": [{"id": "l1", "failed": {"reason": "gone"}}]})), &["l1"]);
    let list = &r.account().groups[0].lists[0];
    assert!(list.content.is_some() && matches!(list.failed, Some(Why::Gone)));
}

// spec: EXT-567
#[test]
fn ext_567_the_last_state_is_shown_at_once_and_written_only_when_it_changed() {
    let mut r = rig("lists-kept-source");
    r.round(&["l1"], &["l1"]);
    let folder = kept::folders(&r.dir.path().join("shale").join("addon-host")).remove(0).1;
    let file = std::fs::read_dir(folder).unwrap().next().unwrap().unwrap().path();
    std::fs::write(&file, b"marker").unwrap();
    r.lists.refresh(&key());
    r.round(&["l1"], &["l1"]);
    assert_eq!(std::fs::read(&file).unwrap(), b"marker", "the same state is not written again");
    r.lists.refresh(&key());
    r.round(&["l1", "l2"], &["l1"]);
    let again = Rig::in_folder(r.dir);
    assert_eq!(entries(&again.account()), ["Bread"]);
    assert!(again.methods().is_empty());
}

// spec: EXT-567
#[test]
fn ext_567_an_answer_for_an_address_that_changed_is_dropped() {
    let mut r = rig("lists-address");
    r.frame(&["l1"]);
    r.answer(Ok(json!({})), &["l1"]);
    let reply = r.link.open.lock().unwrap().pop().unwrap();
    r.lists.configure(vec![input("https://other.example.test")]);
    let _ = reply.send(Ok(overview(&["l1"])));
    r.lists.poll(r.now, &|_| true);
    assert!(r.account().groups.is_empty());
    assert!(kept::folders(&r.dir.path().join("shale").join("addon-host")).is_empty());
}

// spec: EXT-575
#[test]
fn ext_575_the_pack_is_read_from_the_package_once_for_each_installed_generation() {
    let pack = br#"{"grid":24,"line":1.5,"pictures":{"tent":{"paths":["M2 2 L4 4"]}}}"#;
    let mut r = rig("lists-pack");
    let file = r.dir.path().join("shale-source-pinboard.icons.json");
    std::fs::write(&file, pack).unwrap();
    let from = PackFile { package: Package::shipped(r.dir.path().to_path_buf(), "pinboard"), name: "icons.json".into() };
    let at = |installed| AddonInput { pack: Some(from.clone()), installed, ..input(URL) };
    let shown = |r: &Rig| r.lists.pack("pinboard").is_some_and(|p| p.picture("tent").is_some());
    r.lists.configure(vec![at(0)]);
    assert!(shown(&r));
    std::fs::remove_file(&file).unwrap();
    r.lists.configure(vec![at(0)]);
    assert!(shown(&r), "the same generation is not read again");
    r.lists.configure(vec![at(1)]);
    assert!(r.lists.pack("pinboard").is_none());
    // a pack over 512 KiB is not taken
    let mut large = pack.to_vec();
    large.resize(512 * 1024 + 1, b' ');
    std::fs::write(&file, large).unwrap();
    r.lists.configure(vec![at(2)]);
    assert!(r.lists.pack("pinboard").is_none());
    std::fs::write(&file, pack).unwrap();
    r.lists.configure(vec![at(3)]);
    assert!(shown(&r));
    r.lists.configure(vec![input(URL)]);
    assert!(r.lists.pack("pinboard").is_none());
}

// spec: EXT-568, LANG-023
#[test]
fn ext_568_lang_023_hostile_words_of_every_field_come_out_cleaned() {
    let hostile = |word: &str| format!("{word}\na\u{7}b\u{202e}c");
    let mut r = rig("lists-hostile-words");
    let mut odd = input(URL);
    odd.name = hostile("Source");
    odd.accounts[0].name = hostile("Account");
    r.lists.configure(vec![odd]);
    let shown = ["l1", "l2"];
    r.frame(&shown);
    r.answer(Ok(json!({})), &shown);
    let lists = json!([{"id": "l1", "name": hostile("List")}, {"id": "l2", "name": "b"}]);
    let failure = json!({"reason": "broken", "text": hostile("Failure")});
    let groups = json!([{"id": "g1", "name": hostile("Group"), "lists": lists}, {"id": "g2", "name": "c", "failed": failure}]);
    r.answer(Ok(json!({ "groups": groups })), &shown);
    let amount = json!({"raw": hostile("Amount")});
    let entry = json!({"id": "e1", "name": hostile("Entry"), "state": "open", "amount": amount, "added_by": hostile("Dana"), "picture": hostile("tent")});
    let content = json!({"sections": [{"id": "s1", "name": hostile("Section")}], "entries": [entry]});
    r.answer(Ok(json!({"lists": [{"id": "l1", "content": content}, {"id": "l2", "failed": failure}]})), &shown);
    let account = r.account();
    let group = &account.groups[0];
    let list = &group.lists[0];
    let content = list.content.as_ref().unwrap();
    let entry = &content.entries[0];
    let why = |w: &Option<Why>| match w {
        Some(Why::Other(text)) => text.clone(),
        other => panic!("{other:?}"),
    };
    let mut words = vec![
        account.source.clone(),
        account.name.clone(),
        group.name.clone(),
        list.name.clone(),
        content.sections[0].name.clone(),
        entry.name.clone(),
        entry.amount.as_ref().unwrap().raw.clone(),
        entry.added_by.clone().unwrap(),
        why(&account.groups[1].failed),
        why(&group.lists[1].failed),
    ];
    // the picture's name stays as it came (EXT-573): the view cleans it when it shows it
    assert_eq!(entry.picture, Some(hostile("tent")));
    r.lists.refresh(&key());
    r.frame(&shown);
    r.answer(Ok(json!({ "failed": failure })), &shown);
    words.push(why(&r.account().failed));
    for word in words {
        assert!(!word.is_empty() && !word.chars().any(|c| c.is_control() || c == '\u{202e}'), "{word:?}");
    }
}

// spec: EXT-564, LANG-024
#[test]
fn ext_564_lang_024_an_unknown_unit_leaves_the_raw_amount_and_a_time_that_is_none_is_dropped() {
    let mut r = rig("lists-unknown-unit");
    r.frame(&["l1"]);
    r.answer(Ok(json!({})), &["l1"]);
    r.answer(Ok(overview(&["l1"])), &["l1"]);
    let amount = json!({"raw": "2 stone", "number": "2", "unit": "stone"});
    let entry = json!({"id": "e1", "name": "Tent", "state": "open", "amount": amount, "added_at": "2026-99-99T99:99:99Z"});
    r.answer(Ok(json!({"lists": [{"id": "l1", "content": {"entries": [entry]}}]})), &["l1"]);
    let account = r.account();
    let entry = &account.groups[0].lists[0].content.as_ref().unwrap().entries[0];
    let amount = entry.amount.as_ref().unwrap();
    assert_eq!((amount.raw.as_str(), &amount.number), ("2 stone", &None));
    assert_eq!(entry.added_at, None);
}
