//! The engine against a link that records the requests, counts the change files on the disk at each of them and answers as each test says
//! (EXT-598 to EXT-601): no helper runs, nothing waits, and the clock is the test's. The add-on is made up.

use super::changes::account_folder;
use super::*;
use crate::extension::net::NetService;
use crate::list_model::{Entry, NoWrite, Notice, PendingChange, ShownValue, State, Status};
use crate::waiting_changes::Store;
use serde_json::{json, Value};
use shale_fsio::fault::{self, Fault, Step};
use shale_source_protocol::framing::{RpcError, INTERNAL_ERROR};
use shale_source_protocol::{LISTS_LOOK, LISTS_OVERVIEW, LISTS_READ, LISTS_WRITE};
use std::path::Path;
use std::sync::mpsc::Sender;
use std::sync::Mutex;
use test_dir::TestDir;

const URL: &str = "https://pinboard.example.test";

type Reply = Sender<Result<Value, RpcError>>;

struct Fake {
    data_root: PathBuf,
    net: Arc<NetService>,
    /// Method, parameters and the change files on the disk when the request left.
    sent: Mutex<Vec<(String, Value, usize)>>,
    open: Mutex<Vec<Reply>>,
}

impl Link for Fake {
    fn request(&self, method: &str, params: Value) -> Pending {
        let (reply, pending) = Pending::channel();
        let files = change_files(&self.data_root).len();
        self.sent.lock().unwrap().push((method.to_string(), params, files));
        self.open.lock().unwrap().push(reply);
        pending
    }
    fn generation(&self) -> u64 {
        1
    }
    fn allow_account(&self, _: &str) {}
    fn writer(&self) -> Option<Arc<NetService>> {
        Some(self.net.clone())
    }
}

/// The files of the changes that are there, without those in the trash.
fn change_files(folder: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let Ok(entries) = std::fs::read_dir(folder) else { return found };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if path.file_name().is_some_and(|n| n != "trash" && n != "shared-lists") {
                found.extend(change_files(&path));
            }
        } else if path.extension().is_some_and(|x| x == "json") {
            found.push(path);
        }
    }
    found
}

fn writing_net() -> Arc<NetService> {
    let manifest = serde_json::from_value(json!({"id": "pinboard", "version": "1", "protocol": {"min": "1.0", "max": "1.0"}, "read_only": true,
        "shared_lists": {"name": "Lists", "icon": "list", "write": [{"method": "PUT", "path": "/api/a/{id}"}]}}))
    .unwrap();
    let net = NetService::new();
    net.limit_to_reads(Some(&manifest));
    Arc::new(net)
}

fn key() -> Key {
    Key { addon: "pinboard".into(), account: "a1".into() }
}

fn input(url: &str, repeats: bool) -> AddonInput {
    let record = AccountRecord { name: "Home".into(), url: url.into(), ..Default::default() };
    let accounts = vec![AccountInput { id: "a1".into(), name: "Anna".into(), record }];
    AddonInput { id: "pinboard".into(), name: "Pinboard".into(), icon: "list".into(), refresh: 30, write: Some(repeats), accounts, pack: None, installed: 0 }
}

fn entry(id: &str, name: &str, state: &str, amount: Option<&str>) -> Value {
    match amount {
        Some(raw) => json!({"id": id, "name": name, "state": state, "amount": {"raw": raw}}),
        None => json!({"id": id, "name": name, "state": state}),
    }
}

fn bread() -> Vec<Value> {
    vec![entry("e1", "Bread", "open", None)]
}

struct Rig {
    link: Arc<Fake>,
    lists: Lists,
    now: i64,
    dir: Arc<TestDir>,
    /// The list was on the screen at the last frame of the test.
    shown: bool,
}

impl Rig {
    fn new(tag: &str) -> Rig {
        let mut rig = Rig::start(Arc::new(TestDir::new(tag)), false, 1000);
        rig.frame();
        rig.answer(json!({}));
        rig.reading(bread());
        rig
    }

    /// Shale as it starts, on what is in `dir`.
    fn start(dir: Arc<TestDir>, repeats: bool, now: i64) -> Rig {
        let link = Arc::new(Fake { data_root: dir.path().to_path_buf(), net: writing_net(), sent: Mutex::default(), open: Mutex::default() });
        let shared = link.clone();
        let mut lists = Lists::with_links(dir.path().to_path_buf(), Box::new(move |_| shared.clone() as Arc<dyn Link>));
        lists.configure(vec![input(URL, repeats)]);
        Rig { link, lists, now, dir, shown: false }
    }

    /// A restart: the old one is gone before the new one starts.
    fn restart(self) -> Rig {
        let (dir, now) = (self.dir.clone(), self.now + 1000);
        drop(self);
        Rig::start(dir, false, now)
    }

    /// A frame that shows the list.
    fn frame(&mut self) {
        self.shown = true;
        self.lists.in_view(&key(), &["l1".to_string()]);
        self.lists.poll(self.now, &|_| true);
    }

    /// A frame with no list on the screen.
    fn away(&mut self) -> Option<Duration> {
        self.shown = false;
        self.lists.poll(self.now, &|_| true)
    }

    fn answer(&mut self, value: Value) {
        self.reply(Ok(value));
    }

    fn reply(&mut self, answer: Result<Value, RpcError>) {
        let reply = self.link.open.lock().unwrap().pop().expect("a request is out");
        reply.send(answer).unwrap();
        // the screen shows what it showed
        if self.shown {
            self.frame();
        } else {
            self.away();
        }
    }

    /// The add-on stops before anything left.
    fn offline(&mut self) {
        self.reply(Err(RpcError::new(INTERNAL_ERROR, "no")));
    }

    /// The one writing request leaves, and the answer is lost.
    fn lose(&mut self) {
        assert!(self.link.net.writes().pass("a1").unwrap().claim());
        self.offline();
    }

    /// The overview, then, when the list is asked for, its read with these entries.
    fn reading(&mut self, entries: Vec<Value>) {
        assert_eq!(self.last().0, LISTS_OVERVIEW);
        self.answer(json!({"groups": [{"id": "g1", "name": "Crew Ben", "lists": [{"id": "l1", "name": "Week"}]}]}));
        if self.last().0 == LISTS_READ {
            self.answer(json!({"lists": [{"id": "l1", "content": {"entries": entries}}]}));
        }
    }

    fn last(&self) -> (String, Value) {
        let sent = self.link.sent.lock().unwrap();
        let (method, params, _) = sent.last().unwrap();
        (method.clone(), params.clone())
    }

    /// The change of the request that is out, which is a write.
    fn written(&self) -> Value {
        let (method, params) = self.last();
        assert_eq!(method, LISTS_WRITE);
        params["change"].clone()
    }

    fn count(&self, method: &str) -> usize {
        self.link.sent.lock().unwrap().iter().filter(|(m, _, _)| m == method).count()
    }

    fn ask(&mut self, ask: Ask) -> Result<(), AskFail> {
        self.lists.change(&key(), ask)
    }

    /// What the row of the entry `id` shows now; an open entry without amount where the list shows no row for it.
    fn shown(&self, id: &str) -> ShownValue {
        let account = self.account();
        let content = account.groups.first().and_then(|g| g.lists.first()).and_then(|l| l.content.as_ref());
        let row = content.and_then(|c| c.entries.iter().find(|e| e.id == id));
        row.map_or(ShownValue { state: State::Open, amount: None, added_at: None }, Entry::shown)
    }

    fn done_of(&self, id: &str) -> Ask {
        Ask::Done { list: "l1".into(), entry: id.into(), seen: self.shown(id) }
    }

    fn put_back_of(&self, id: &str) -> Ask {
        Ask::PutBack { list: "l1".into(), entry: id.into(), seen: self.shown(id) }
    }

    fn amount_of(&self, id: &str, amount: &str) -> Ask {
        Ask::Amount { list: "l1".into(), entry: id.into(), amount: amount.into(), seen: self.shown(id) }
    }

    fn done(&mut self) -> Result<(), AskFail> {
        self.ask(self.done_of("e1"))
    }

    fn amount(&mut self, amount: &str) -> Result<(), AskFail> {
        self.ask(self.amount_of("e1", amount))
    }

    fn add(&mut self, name: &str) -> Result<(), AskFail> {
        self.ask(Ask::Add { list: "l1".into(), name: name.into(), amount: None })
    }

    fn account(&self) -> Arc<Account> {
        self.lists.accounts("pinboard").remove(0)
    }

    fn changes(&self) -> Vec<PendingChange> {
        self.account().waiting.changes.clone()
    }

    fn files(&self) -> usize {
        change_files(self.dir.path()).len()
    }

    fn entries(&self) -> Vec<Entry> {
        self.account().groups[0].lists[0].content.clone().unwrap().entries
    }

    /// What the entry `id` shows as not yet read: the status, the state and the amount.
    fn marked(&self, id: &str) -> Option<(Status, Option<State>, Option<String>)> {
        let entry = self.entries().into_iter().find(|e| e.id == id).expect("the entry is shown");
        entry.pending.map(|p| (p.status, p.wanted.state, p.wanted.amount))
    }

    /// The server takes the change that is out, and the list then shows `entries`.
    fn take(&mut self, entries: Vec<Value>) {
        self.answer(json!({"outcome": "done"}));
        self.reading(entries);
    }

    /// No list on the screen for a long time: what is due is sent.
    fn wait(&mut self) {
        self.now += 700;
        self.away();
    }
}

// spec: EXT-598
#[test]
fn ext_598_each_change_is_on_the_disk_before_its_request_leaves_and_goes_when_it_is_done() {
    let mut r = Rig::new("lists-ops");
    let ticked = vec![entry("e1", "Bread", "done", None)];
    r.done().unwrap();
    assert_eq!((r.files(), r.count(LISTS_WRITE)), (1, 0));
    r.frame();
    assert_eq!(r.written()["op"], "done");
    assert_eq!(r.link.sent.lock().unwrap().last().unwrap().2, 1, "on the disk when it left");
    r.take(ticked);
    r.ask(r.put_back_of("e1")).unwrap();
    r.frame();
    assert_eq!(r.written()["op"], "reopen");
    r.take(bread());
    r.amount(" 2 l ").unwrap();
    r.frame();
    assert_eq!((r.written()["op"].clone(), r.written()["wanted"]["amount"].clone()), (json!("amount"), json!("2 l")));
    let two = entry("e1", "Bread", "open", Some("2 l"));
    r.take(vec![two.clone()]);
    r.add("Milk").unwrap();
    r.frame();
    assert_eq!((r.written()["op"].clone(), r.written()["name"].clone()), (json!("add"), json!("Milk")));
    r.take(vec![two, entry("e2", "milk", "open", None)]);
    assert_eq!((r.files(), r.changes().len(), r.account().waiting.notices.len()), (0, 0, 0));
}

// spec: EXT-598
#[test]
fn ext_598_offline_changes_wait_longer_each_time_and_are_sent_once_in_order() {
    let mut r = Rig::new("lists-offline");
    r.done().unwrap();
    r.add("Milk").unwrap();
    r.away();
    r.offline();
    assert_eq!(r.changes().iter().map(|c| c.status.clone()).collect::<Vec<_>>(), [Status::Waiting, Status::Waiting]);
    r.now += 9;
    r.away();
    assert_eq!(r.count(LISTS_WRITE), 1);
    r.now += 1;
    r.away();
    assert_eq!(r.written()["op"], "done");
    r.take(vec![entry("e1", "Bread", "done", None)]);
    assert_eq!(r.written()["op"], "add");
    r.take(vec![entry("e1", "Bread", "done", None), entry("e2", "Milk", "open", None)]);
    for _ in 0..3 {
        r.wait();
    }
    assert_eq!((r.count(LISTS_WRITE), r.files()), (3, 0));
}

// spec: EXT-598
#[test]
fn ext_598_nothing_is_asked_with_nothing_in_view_and_nothing_waiting_and_a_waiting_change_wakes() {
    let dir = Arc::new(TestDir::new("lists-wake"));
    let mut quiet = Rig::start(dir, false, 1000);
    assert_eq!(quiet.away(), None);
    assert!(quiet.link.sent.lock().unwrap().is_empty());
    let mut r = Rig::new("lists-wake-waiting");
    r.done().unwrap();
    let mut r = r.restart();
    assert!(r.away().is_some());
    r.answer(json!({}));
    r.reading(bread());
    assert_eq!(r.written()["op"], "done");
}

// spec: EXT-598
#[test]
fn ext_598_after_a_restart_a_change_that_was_being_sent_is_looked_at_and_the_others_stay() {
    let mut r = Rig::new("lists-restart");
    r.done().unwrap();
    r.away();
    let mut r = r.restart();
    r.away();
    r.answer(json!({}));
    r.reading(bread());
    assert_eq!(r.last().0, LISTS_LOOK);
    assert_eq!(r.changes()[0].status, Status::NotKnown { can_send_again: false });
    r.answer(json!({"now": {"state": "done"}}));
    assert_eq!((r.files(), r.count(LISTS_WRITE)), (0, 0));
}

/// A change whose answer was lost, with the look that follows.
fn lost(tag: &str, repeats: bool, add: bool) -> Rig {
    let mut r = Rig::new(tag);
    r.lists.configure(vec![input(URL, repeats)]);
    if add {
        r.add("Milk").unwrap();
    } else {
        r.done().unwrap();
    }
    r.away();
    r.lose();
    r.away();
    assert_eq!(r.last().0, LISTS_LOOK);
    r
}

// spec: EXT-598
#[test]
fn ext_598_a_look_after_a_lost_answer_ends_repeats_asks_or_shows_the_other_value() {
    let mut arrived = lost("lists-lost-done", false, true);
    arrived.answer(json!({"now": {"state": "open"}}));
    assert_eq!((arrived.files(), arrived.count(LISTS_WRITE)), (0, 1));

    let mut harmless = lost("lists-lost-again", false, false);
    harmless.answer(json!({"now": {"state": "open"}}));
    harmless.wait();
    assert_eq!(harmless.count(LISTS_WRITE), 2);

    let mut repeats = lost("lists-lost-repeats", true, true);
    repeats.answer(json!({"now": {"state": "absent"}}));
    repeats.wait();
    assert_eq!(repeats.count(LISTS_WRITE), 2);

    let mut asks = lost("lists-lost-asks", false, true);
    asks.answer(json!({"now": {"state": "absent"}}));
    asks.wait();
    assert_eq!((asks.count(LISTS_WRITE), asks.changes()[0].status.clone()), (1, Status::NotKnown { can_send_again: true }));
    let change = asks.changes()[0].id.clone();
    asks.ask(Ask::SendAgain { change }).unwrap();
    asks.away();
    assert_eq!(asks.written()["op"], "add");

    let mut other = lost("lists-lost-other", false, false);
    other.answer(json!({"now": {"state": "absent"}}));
    assert!(matches!(other.changes()[0].status, Status::Different { .. }));
    assert_eq!(other.count(LISTS_WRITE), 1);
}

/// A wanted amount of 2 l that somebody else's 3 l is in the way of.
fn different(tag: &str) -> (Rig, String) {
    let mut r = Rig::new(tag);
    r.amount("2 l").unwrap();
    r.away();
    r.answer(json!({"outcome": "different", "now": {"state": "open", "amount": "3 l"}}));
    r.reading(vec![entry("e1", "Bread", "open", Some("3 l"))]);
    let change = r.changes()[0].id.clone();
    assert!(matches!(r.changes()[0].status, Status::Different { .. }));
    r.wait();
    assert_eq!(r.count(LISTS_WRITE), 1);
    (r, change)
}

// spec: EXT-599
#[test]
fn ext_599_a_value_somebody_else_changed_is_kept_or_overwritten_only_as_the_person_says() {
    let (mut theirs, change) = different("lists-theirs");
    theirs.ask(Ask::KeepTheirs { change }).unwrap();
    theirs.wait();
    assert_eq!((theirs.files(), theirs.count(LISTS_WRITE)), (0, 1));
    for (tag, amount, wanted) in [("lists-mine", None, "2 l"), ("lists-sum", Some("5 l"), "5 l")] {
        let (mut r, change) = different(tag);
        r.ask(Ask::TakeMine { change, amount: amount.map(str::to_string) }).unwrap();
        r.wait();
        assert_eq!((r.written()["seen"]["amount"].clone(), r.written()["wanted"]["amount"].clone()), (json!("3 l"), json!(wanted)));
        assert_eq!(r.files(), 1);
    }
}

// spec: EXT-599
#[test]
fn ext_599_a_refused_key_keeps_every_change_and_sends_nothing_more() {
    let mut r = Rig::new("lists-key");
    r.done().unwrap();
    r.add("Milk").unwrap();
    r.away();
    r.answer(json!({"outcome": "refused", "failed": {"reason": "refused_key"}}));
    for _ in 0..3 {
        r.wait();
    }
    assert_eq!((r.count(LISTS_WRITE), r.changes().len()), (1, 2));
    assert_eq!(r.account().waiting.notices, [Notice::Stopped { list: None, why: crate::list_model::Why::RefusedKey }]);
    r.lists.refresh(&key());
    r.away();
    r.reading(bread());
    assert_eq!(r.written()["op"], "add", "the refused one waits for the person");
}

// spec: EXT-598
#[test]
fn ext_598_two_changes_of_one_entry_go_in_order_each_from_the_value_before() {
    let mut r = Rig::new("lists-chain");
    r.done().unwrap();
    r.ask(r.put_back_of("e1")).unwrap();
    let shown = r.account().groups[0].lists[0].content.clone().unwrap().entries.remove(0).pending.unwrap();
    assert_eq!((shown.count, shown.wanted.state), (2, Some(crate::list_model::State::Open)));
    r.away();
    assert_eq!(r.written()["op"], "done");
    r.take(vec![entry("e1", "Bread", "done", None)]);
    assert_eq!((r.written()["op"].clone(), r.written()["seen"]["state"].clone()), (json!("reopen"), json!("done")));
}

// spec: EXT-598
#[test]
fn ext_598_ticking_off_an_entry_that_waits_to_be_added_takes_the_add_back() {
    let mut r = Rig::new("lists-withdraw");
    r.add("Milk").unwrap();
    r.ask(r.amount_of("\u{1}milk", "2 l")).unwrap();
    assert_eq!((r.files(), r.changes()[0].wanted.amount.clone()), (1, Some("2 l".to_string())));
    r.ask(r.done_of("\u{1}milk")).unwrap();
    r.wait();
    assert_eq!((r.files(), r.count(LISTS_WRITE)), (0, 0));
}

// spec: EXT-600
#[test]
fn ext_600_a_waiting_change_is_taken_back_by_discarding_it() {
    let mut r = Rig::new("lists-undo-waiting");
    r.done().unwrap();
    r.ask(Ask::Undo).unwrap();
    assert_eq!(r.files(), 0);
    assert_eq!(r.ask(Ask::Undo), Err(AskFail::NothingToUndo));
    r.add("Milk").unwrap();
    r.ask(r.done_of("\u{1}milk")).unwrap();
    r.ask(Ask::Undo).unwrap();
    assert_eq!(r.files(), 1, "the withdrawn add waits again");
    r.ask(Ask::Undo).unwrap();
    r.done().unwrap();
    r.away();
    assert_eq!(r.ask(Ask::Undo), Err(AskFail::NotYet), "it is being sent");
}

// spec: EXT-600
#[test]
fn ext_600_a_done_change_is_taken_back_by_the_opposite_one_which_overwrites_nothing() {
    let mut r = Rig::new("lists-undo-done");
    r.done().unwrap();
    r.away();
    r.take(vec![entry("e1", "Bread", "done", None)]);
    r.ask(Ask::Undo).unwrap();
    r.away();
    assert_eq!((r.written()["op"].clone(), r.written()["seen"]["state"].clone()), (json!("reopen"), json!("done")));
    r.answer(json!({"outcome": "different", "now": {"state": "absent"}}));
    assert!(matches!(r.changes()[0].status, Status::Different { .. }));
    assert_eq!(r.ask(Ask::Undo), Err(AskFail::NothingToUndo));
}

// spec: EXT-600
#[test]
fn ext_600_an_added_entry_is_taken_back_by_its_id_from_the_reading_or_it_is_said() {
    let mut found = Rig::new("lists-undo-add");
    found.add("Milk").unwrap();
    found.away();
    found.take(vec![entry("e1", "Bread", "open", None), entry("e2", "MILK", "open", None)]);
    found.ask(Ask::Undo).unwrap();
    found.away();
    assert_eq!((found.written()["op"].clone(), found.written()["entry"].clone()), (json!("done"), json!("e2")));

    let mut not = Rig::new("lists-undo-lost");
    not.add("Milk").unwrap();
    not.away();
    not.take(bread());
    assert_eq!(not.ask(Ask::Undo), Err(AskFail::CannotFind));
    assert!(matches!(not.account().waiting.notices[..], [Notice::NotAsWanted { .. }]));
    not.wait();
    assert_eq!(not.count(LISTS_WRITE), 1);
}

// spec: EXT-598
#[test]
fn ext_598_a_change_the_disk_does_not_take_is_said_and_not_sent() {
    let mut r = Rig::new("lists-full");
    let armed = fault::arm(Step::Write, 0, Fault::NoSpace);
    assert!(matches!(r.done(), Err(AskFail::NotSaved(_))));
    drop(armed);
    r.wait();
    assert_eq!((r.files(), r.changes().len(), r.count(LISTS_WRITE)), (0, 0, 0));
}

// spec: EXT-598
#[test]
fn ext_598_while_another_shale_sends_a_change_is_kept_and_shown_and_not_sent() {
    let mut r = Rig::new("lists-busy");
    let other = Store::new(account_folder(r.dir.path(), "pinboard", "a1")).sender().unwrap();
    r.done().unwrap();
    r.away();
    assert!(r.account().waiting.other_sends);
    assert_eq!((r.files(), r.changes().len(), r.count(LISTS_WRITE)), (1, 1, 0));
    drop(other);
    r.wait();
    assert_eq!(r.written()["op"], "done");
}

// spec: EXT-599
#[test]
fn ext_599_a_file_that_cannot_be_read_is_named_and_nothing_is_sent_until_it_is_put_aside() {
    let mut r = Rig::new("lists-unreadable");
    r.done().unwrap();
    let bad = change_files(r.dir.path())[0].with_file_name("99.json");
    std::fs::write(&bad, "not a change").unwrap();
    r.lists.refresh(&key());
    r.away();
    r.reading(bread());
    r.wait();
    assert_eq!(r.count(LISTS_WRITE), 0);
    let file = r.account().waiting.unreadable[0].file.clone();
    r.ask(Ask::PutAside { file }).unwrap();
    r.wait();
    assert_eq!(r.written()["op"], "done");
}

// spec: EXT-598
#[test]
fn ext_598_nothing_of_one_address_is_sent_to_another() {
    let mut r = Rig::new("lists-address");
    r.done().unwrap();
    let other = "https://corkboard.example.test";
    r.lists.configure(vec![input(other, false)]);
    // the other address works in full: it is told the account and read
    r.frame();
    r.answer(json!({}));
    r.reading(bread());
    for _ in 0..3 {
        r.wait();
    }
    assert_eq!((r.files(), r.count(LISTS_WRITE)), (1, 0));
    assert_eq!(r.changes()[0].status, Status::OtherAddress);
    assert_eq!(r.account().waiting.no_write, None::<NoWrite>);

    // the same steps at its own address send it: the set-up could have sent
    r.lists.configure(vec![input(URL, false)]);
    r.frame();
    r.answer(json!({}));
    r.reading(bread());
    assert_eq!((r.count(LISTS_WRITE), r.written()["op"].clone()), (1, json!("done")));
}

// spec: EXT-597, EXT-598
#[test]
fn ext_598_a_refusal_as_offline_is_looked_at_before_anything_is_sent_again() {
    let mut r = Rig::new("lists-refused-offline");
    r.done().unwrap();
    r.away();
    assert!(r.link.net.writes().pass("a1").unwrap().claim());
    r.answer(json!({"outcome": "refused", "failed": {"reason": "offline"}}));
    r.wait();
    assert_eq!((r.last().0.as_str(), r.count(LISTS_WRITE)), (LISTS_LOOK, 1));
}

// spec: EXT-599
#[test]
fn ext_599_a_reading_keeps_what_waits_and_frames_read_no_files() {
    let mut r = Rig::new("lists-frames");
    r.done().unwrap();
    r.away();
    r.offline();
    r.lists.refresh(&key());
    r.frame();
    r.reading(bread());
    r.offline();
    let pending = r.account().groups[0].lists[0].content.clone().unwrap().entries.remove(0).pending.unwrap();
    assert_eq!(pending.wanted.state, Some(crate::list_model::State::Done));
    let reads = r.lists.addons[0].accounts[0].changes.reads;
    for _ in 0..1000 {
        r.frame();
    }
    assert!(r.lists.addons[0].accounts[0].changes.reads <= reads + 1);
}

// spec: EXT-595, EXT-600
#[test]
fn ext_600_an_add_is_compared_and_taken_back_by_the_id_the_answer_names() {
    // a server that knows the thing under another spelling: only the id of its answer finds it
    let spelled = || vec![entry("e1", "Bread", "open", None), entry("e2", "K\u{e4}sebr\u{f6}tchen", "open", None)];
    let mut named = Rig::new("lists-add-named");
    named.add("kasebrotchen").unwrap();
    named.frame();
    named.answer(json!({"outcome": "done", "entry": "e2"}));
    named.reading(spelled());
    assert!(named.account().waiting.notices.is_empty());
    named.ask(Ask::Undo).unwrap();
    named.away();
    assert_eq!((named.written()["op"].clone(), named.written()["entry"].clone()), (json!("done"), json!("e2")));

    // an answer without an id: the entry is looked for by its name, as before
    let mut unnamed = Rig::new("lists-add-unnamed");
    unnamed.add("kasebrotchen").unwrap();
    unnamed.frame();
    unnamed.take(spelled());
    assert!(matches!(unnamed.account().waiting.notices[..], [Notice::NotAsWanted { .. }]));
    assert_eq!(unnamed.ask(Ask::Undo), Err(AskFail::CannotFind));
}

// spec: EXT-597
#[test]
fn ext_597_an_add_whose_answer_was_lost_is_compared_by_the_id_the_look_names() {
    let mut r = Rig::new("lists-add-lost-named");
    r.add("kasebrotchen").unwrap();
    r.away();
    r.lose();
    r.away();
    assert_eq!(r.last().0, LISTS_LOOK);
    r.answer(json!({"now": {"state": "open"}, "entry": "e2"}));
    r.reading(vec![entry("e1", "Bread", "open", None), entry("e2", "K\u{e4}sebr\u{f6}tchen", "open", None)]);
    assert!(r.account().waiting.notices.is_empty());
    r.ask(Ask::Undo).unwrap();
    r.away();
    assert_eq!(r.written()["entry"], "e2");
}

// spec: EXT-598, EXT-599
#[test]
fn ext_599_a_change_the_server_took_is_shown_until_its_reading_is_in() {
    let shown = |state, amount: Option<&str>| Some((Status::Sending, Some(state), amount.map(str::to_string)));
    let mut r = Rig::new("lists-taken");
    r.amount("2 l").unwrap();
    r.frame();
    r.answer(json!({"outcome": "done"}));
    assert_eq!(r.marked("e1"), shown(State::Open, Some("2 l")));
    assert_eq!((r.changes().len(), r.files()), (0, 0));
    r.reading(vec![entry("e1", "Bread", "open", Some("2 l"))]);
    assert_eq!(r.marked("e1"), None);

    // a reading that fails leaves the mark, and ticking off keeps the amount
    r.done().unwrap();
    r.frame();
    r.answer(json!({"outcome": "done"}));
    r.offline();
    assert_eq!(r.marked("e1"), shown(State::Done, Some("2 l")));
    r.lists.refresh(&key());
    r.frame();
    let ticked = entry("e1", "Bread", "done", Some("2 l"));
    r.reading(vec![ticked.clone()]);
    assert_eq!(r.marked("e1"), None);

    // an added entry has the id the answer names
    r.add("Milk").unwrap();
    r.frame();
    r.answer(json!({"outcome": "done", "entry": "e2"}));
    assert_eq!((r.marked("e2"), r.entries().len(), r.files()), (shown(State::Open, None), 2, 0));
    r.reading(vec![ticked, entry("e2", "Milk", "open", None)]);
    assert_eq!((r.marked("e2"), r.account().waiting.notices.len()), (None, 0));
}

// spec: EXT-598
#[test]
fn ext_598_the_next_change_starts_from_the_value_the_server_took() {
    let mut r = Rig::new("lists-taken-next");
    let taken = |r: &mut Rig| {
        r.frame();
        r.answer(json!({"outcome": "done"}));
    };
    r.amount("2 l").unwrap();
    taken(&mut r);
    r.amount("3 l").unwrap();
    r.reading(vec![entry("e1", "Bread", "open", Some("2 l"))]);
    assert_eq!((r.written()["seen"]["amount"].clone(), r.written()["wanted"]["amount"].clone()), (json!("2 l"), json!("3 l")));
    taken(&mut r);
    r.done().unwrap();
    r.reading(vec![entry("e1", "Bread", "open", Some("3 l"))]);
    assert_eq!((r.written()["op"].clone(), r.written()["seen"]["amount"].clone()), (json!("done"), json!("3 l")));
    taken(&mut r);
    r.ask(r.put_back_of("e1")).unwrap();
    r.reading(vec![entry("e1", "Bread", "done", Some("3 l"))]);
    assert_eq!((r.written()["op"].clone(), r.written()["seen"]["state"].clone()), (json!("reopen"), json!("done")));
    assert!(r.account().waiting.notices.is_empty());
}

// spec: EXT-595, EXT-598
#[test]
fn ext_598_an_entry_added_a_moment_ago_is_used_by_its_id() {
    let mut r = Rig::new("lists-taken-added");
    r.add("Milk").unwrap();
    r.frame();
    r.answer(json!({"outcome": "done", "entry": "e2"}));
    r.add("MILK").unwrap();
    assert_eq!(r.files(), 0, "it is there already");
    r.ask(r.done_of("e2")).unwrap();
    assert_eq!(r.marked("e2"), Some((Status::Waiting, Some(State::Done), None)));
    // the reading of the add fails, so the tick leaves before the list was read
    r.offline();
    assert_eq!((r.written()["op"].clone(), r.written()["entry"].clone()), (json!("done"), json!("e2")));
    r.answer(json!({"outcome": "done"}));
    r.reading(vec![entry("e1", "Bread", "open", None), entry("e2", "Milk", "done", None)]);
    assert_eq!((r.marked("e2"), r.account().waiting.notices.len()), (None, 0));
}

// spec: EXT-602, KOW-009
#[test]
fn ext_602_a_change_says_the_value_the_row_showed_and_not_the_newest_one() {
    let mut r = Rig::new("lists-drawn");
    // the row was drawn with 2 l, and the newest reading has no amount
    let seen = ShownValue { state: State::Open, amount: Some("2 l".into()), added_at: None };
    r.ask(Ask::Done { list: "l1".into(), entry: "e1".into(), seen }).unwrap();
    r.away();
    // the break: the value seen is taken from the newest reading, and a change by someone else is written over
    assert_eq!(r.written()["seen"], json!({"state": "open", "amount": "2 l"}));
}

// spec: EXT-602
#[test]
fn ext_602_what_somebody_else_did_already_is_not_done_again() {
    let mut r = Rig::start(Arc::new(TestDir::new("lists-drawn-done")), false, 1000);
    r.frame();
    r.answer(json!({}));
    r.reading(vec![entry("e1", "Bread", "done", None)]);
    // the row was drawn before somebody else ticked it off
    let seen = ShownValue { state: State::Open, amount: None, added_at: None };
    r.ask(Ask::Done { list: "l1".into(), entry: "e1".into(), seen }).unwrap();
    assert_eq!(r.files(), 0, "the newest value says there is nothing to do");
}

// spec: EXT-602
// the break: ask only whether the text is the newest amount: an amount box saved as it was opened asks a question, or writes the old amount
#[test]
fn ext_602_an_amount_saved_as_it_was_shown_is_no_change() {
    let mut r = Rig::new("lists-amount-same");
    // the row was drawn with 2 l, and the newest reading has no amount
    let seen = ShownValue { state: State::Open, amount: Some("2 l".into()), added_at: None };
    r.ask(Ask::Amount { list: "l1".into(), entry: "e1".into(), amount: "2 l".into(), seen }).unwrap();
    assert_eq!(r.files(), 0, "nothing waits");
}

/// Bread as a reading has it, added at `at`.
fn bread_added(at: &str) -> Vec<Value> {
    vec![json!({"id": "e1", "name": "Bread", "state": "open", "added_at": at})]
}

/// The list has bread that was added at `at`.
fn added(tag: &str, at: &str) -> Rig {
    let mut r = Rig::start(Arc::new(TestDir::new(tag)), false, 1000);
    r.frame();
    r.answer(json!({}));
    r.reading(bread_added(at));
    r
}

// spec: KOW-009, EXT-596
#[test]
fn kow_009_a_tick_off_says_when_the_entry_it_saw_was_added() {
    let mut r = added("lists-added-at", "2026-03-02T00:00:00Z");
    r.done().unwrap();
    r.away();
    // the break: the request names no time, and an entry added again since is removed
    assert_eq!(r.written()["seen_added_at"], "2026-03-02T00:00:00Z");
    assert_eq!(r.written()["seen"], json!({"state": "open"}));

    let mut older = added("lists-added-before", "2026-03-02T00:00:00Z");
    let seen = ShownValue { added_at: crate::note_props::parse_timestamp("2026-03-01T00:00:00Z"), ..older.shown("e1") };
    older.ask(Ask::Done { list: "l1".into(), entry: "e1".into(), seen }).unwrap();
    older.away();
    let sent = older.written()["seen_added_at"].as_str().and_then(crate::note_props::parse_timestamp);
    assert_eq!(sent, crate::note_props::parse_timestamp("2026-03-01T00:00:00Z"), "the time the row had");
}

// spec: KOW-009, EXT-598
#[test]
fn kow_009_a_tick_off_sent_again_after_a_lost_answer_keeps_the_time() {
    let mut r = added("lists-added-lost", "2026-03-02T00:00:00Z");
    r.done().unwrap();
    r.away();
    r.lose();
    r.away();
    r.answer(json!({"now": {"state": "open"}}));
    r.wait();
    // the break: the look, which gives no time, counts as another value than the one kept
    assert_eq!(r.count(LISTS_WRITE), 2);
    let sent = r.link.sent.lock().unwrap();
    let again = sent.iter().rfind(|(m, _, _)| m == LISTS_WRITE).unwrap();
    assert_eq!(again.1["change"]["seen_added_at"], "2026-03-02T00:00:00Z");
}
