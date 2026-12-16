//! The index of the forge add-on in the window (FRG-202, FRG-212): what is read out of the generic index file and what is not, the joining of the asks for a new snapshot, the add-on
//! being on or off, the search `g:` with the server's rows after the local ones, and the timing of the server search against a link that records its requests.

use super::*;
use crate::extension::forge::testing::RecordingLink;
use crate::extension::services::index::Index;
use crate::forge::index_tests::{account, global};
use crate::forge::Kind;
use crate::ui_test_support::poll_until;
use serde_json::json;
use shale_source_protocol::{Changes, Envelope, Family, ForgeCiState, ForgeItemState, ForgeLabel, ForgeUser, Item as IndexItem};
use std::sync::atomic::Ordering;

const HOST: &str = "https://git.example.test";

fn forge_item(id: &str, kind: ForgeItemKind, title: &str, url: &str) -> ForgeItem {
    ForgeItem {
        account: "home".into(),
        repo: "ada/shale".into(),
        kind,
        id: id.into(),
        title: title.into(),
        state: ForgeItemState::Open,
        labels: vec![ForgeLabel { name: "bug".into(), colour: "ff0000".into() }],
        author: Some(ForgeUser { login: "ada".into(), display_name: String::new(), avatar_url: String::new() }),
        assignees: vec![],
        updated: "2026-12-10T10:00:00Z".into(),
        comment_count: 2,
        ci: ForgeCiState::None,
        url: url.into(),
        draft: false,
        head: None,
        base: None,
        head_sha: None,
    }
}

/// An item of the index as the add-on's contract says it is made: the id is `issue/12`, the payload the JSON of the item.
fn index_item(id: &str, collection: &str, payload: Option<serde_json::Value>) -> IndexItem {
    IndexItem { id: id.into(), collection: collection.into(), family: Family::Generic, envelope: Envelope { title: "ada/shale#12 Title".into(), ..Envelope::default() }, body: None, attachments: vec![], payload: payload.map(Payload::Other) }
}

fn of(fi: &ForgeItem) -> IndexItem {
    index_item(&format!("{}/{}", fi.kind.as_str(), fi.id), &fi.repo, Some(serde_json::to_value(fi).unwrap()))
}

/// An index of the add-on as the worker reads it, and how it was read: the locks that were taken (the keys, then each collection) and the most items one of them gave.
#[derive(Default)]
struct Plain {
    index: Mutex<Index>,
    locks: std::sync::atomic::AtomicUsize,
    most: std::sync::atomic::AtomicUsize,
    /// the worker waits in `items` while this is set (a test holds it to switch the add-on off in the middle of a run)
    hold: Mutex<bool>,
    released: std::sync::Condvar,
}

impl Reader for Plain {
    fn keys(&self) -> Vec<(String, String)> {
        self.locks.fetch_add(1, Ordering::Relaxed);
        lock(&self.index).collection_keys()
    }

    fn items(&self, account: &str, collection: &str) -> Vec<IndexItem> {
        let mut held = lock(&self.hold);
        while *held {
            held = self.released.wait(held).unwrap_or_else(|e| e.into_inner());
        }
        drop(held);
        self.locks.fetch_add(1, Ordering::Relaxed);
        let items = lock(&self.index).items_of(account, collection);
        self.most.fetch_max(items.len(), Ordering::Relaxed);
        items
    }
}

/// An index with one batch for each account (the batch of an account holds each id once).
fn index_of(batches: Vec<(&str, Vec<IndexItem>)>) -> Plain {
    let plain = Plain::default();
    for (account, items) in batches {
        lock(&plain.index).apply(&Changes { account: account.into(), collection: "ada/shale".into(), upserts: items, ..Changes::default() });
    }
    plain
}

fn good_issue() -> ForgeItem {
    forge_item("12", ForgeItemKind::Issue, "Search crashes", &format!("{HOST}/ada/shale/issues/12"))
}

// spec: FRG-212
#[test]
fn frg_212_only_items_that_are_what_the_contract_says_are_read_out_of_the_index_file_in_a_fixed_order() {
    let repo = ForgeRepo { account: "home".into(), full_name: "ada/shale".into(), url: format!("{HOST}/ada/shale"), updated: "2026-12-10T10:00:00Z".into(), ..ForgeRepo::default() };
    let pull = forge_item("7", ForgeItemKind::Pull, "A pull", &format!("{HOST}/ada/shale/pulls/7"));
    let items = vec![
        index_item("repo", "ada/shale", Some(serde_json::to_value(&repo).unwrap())),
        of(&pull),
        of(&good_issue()),
        // the id of the index does not say what the payload says
        index_item("issue/13", "ada/shale", Some(serde_json::to_value(good_issue()).unwrap())),
        // another collection than the repository of the item
        index_item("issue/18", "ada/other", Some(serde_json::to_value(forge_item("18", ForgeItemKind::Issue, "Elsewhere", &format!("{HOST}/ada/shale/issues/18"))).unwrap())),
        // an address that is not an http(s) address fails the check of its type
        of(&forge_item("14", ForgeItemKind::Issue, "Bad address", "javascript:alert(1)")),
        // a run is not in the index, and an item with no payload or one that is no item is dropped
        of(&forge_item("15", ForgeItemKind::Run, "A run", &format!("{HOST}/ada/shale/actions/runs/15"))),
        index_item("issue/16", "ada/shale", None),
        index_item("issue/17", "ada/shale", Some(json!({"nothing": "like an item"}))),
    ];
    // (and a batch of another account whose repository says it is the account `home`'s)
    let strange = index_item("repo", "ada/shale", Some(serde_json::to_value(&repo).unwrap()));
    let raws = read_raws(&index_of(vec![("home", items), ("elsewhere", vec![strange])]));
    let said: Vec<(Thing, String)> = raws.iter().map(|r| (r.thing, r.item.id.clone())).collect();
    assert_eq!(said, [(Thing::Issue, "12".to_string()), (Thing::Pull, "7".to_string()), (Thing::Repo, String::new())], "in the order of account, repository, thing and id, whatever the map said");
    assert_eq!((raws[0].item.title.as_str(), raws[0].item.author.as_str(), raws[0].item.updated), ("Search crashes", "ada", 1_796_896_800));
    assert_eq!(raws[2].item.title, "ada/shale");
    // a snapshot of them has the addresses of what is on the account's server
    let snap = Snapshot::build(&raws, &[account("home", HOST, Kind::Forgejo, &["ada/shale"])], 1);
    assert_eq!(snap.find_address(&format!("{HOST}/ada/shale/issues/12")).map(|e| e.title.as_str()), Some("Search crashes"));
}

// spec: FRG-212
#[test]
fn frg_212_an_index_with_nothing_the_contract_allows_is_nothing_and_a_good_item_is_read() {
    assert!(read_raws(&Plain::default()).is_empty(), "no collection");
    assert!(read_raws(&index_of(vec![("home", vec![])])).is_empty(), "a collection with no item");
    assert!(read_raws(&index_of(vec![("home", vec![index_item("issue/12", "ada/shale", Some(json!("not an item")))])])).is_empty());
    assert_eq!(read_raws(&index_of(vec![("home", vec![of(&good_issue())])])).len(), 1);
}

// spec: FRG-212
#[test]
fn frg_212_the_asks_for_a_snapshot_that_come_while_one_is_made_are_one_more_run_and_not_one_each() {
    let mut gate = Gate::default();
    assert!(gate.ask(true), "the first ask starts a worker");
    assert!(!gate.ask(true) && !gate.ask(false) && !gate.ask(true), "the others join it");
    assert_eq!(gate.take(), Some(true), "one run decodes the index again");
    assert!(!gate.ask(false), "an ask while the worker works is for its next look");
    assert_eq!(gate.take(), Some(false), "the accounts changed and the index did not: no decode");
    assert_eq!(gate.take(), None, "nothing is left, and the worker is not running any more");
    assert!(gate.ask(false), "so the next ask starts one");
    assert_eq!(gate.take(), Some(false));
    assert_eq!(gate.take(), None);
}

// spec: FRG-202, FRG-212
#[test]
fn frg_212_the_snapshot_follows_the_add_on_being_on_and_the_accounts_and_is_dropped_with_them() {
    let _g = global();
    index::install(None);
    let home = account("home", HOST, Kind::Forgejo, &["ada/shale"]);
    sync_state(true, &[]);
    assert!(index::current().is_none(), "no account: no snapshot");
    sync_state(true, std::slice::from_ref(&home));
    poll_until("the snapshot of the first account", || index::current().is_some());
    assert!(index::current().unwrap().is_empty(), "no index was decoded: it has nothing");
    let first = index::current().unwrap().number;
    sync_state(true, std::slice::from_ref(&home));
    assert_eq!(index::current().unwrap().number, first, "a frame where nothing changed makes no snapshot");
    let renamed = account("home", HOST, Kind::Forgejo, &["ada/shale", "ada/docs"]);
    sync_state(true, &[renamed]);
    poll_until("a new snapshot for the new account settings", || index::current().is_some_and(|s| s.number > first));
    sync_state(false, &[home]);
    assert!(index::current().is_none(), "the add-on is off");
    sync_state(false, &[]);
    assert!(index::current().is_none());
}

// spec: FRG-202
#[test]
fn frg_202_the_add_on_is_a_search_source_only_for_an_add_on_with_a_window_and_with_no_snapshot_it_finds_nothing() {
    let _g = global();
    assert!(own_search("zammad", "Zammad").is_none());
    let search = own_search(ADDON, "Forges").expect("the forge add-on searches its own index");
    index::install(None);
    assert!(search.run("search", 10).is_empty(), "the add-on is off or has no account: no hit");
}

fn snapshot_with_one_issue() -> Snapshot {
    let raw = Raw { account: "home".into(), repo: "ada/shale".into(), thing: Thing::Issue, item: item_in(&good_issue()) };
    Snapshot::build(&[raw], &[account("home", HOST, Kind::Forgejo, &["ada/shale"])], index::next_number())
}

// spec: FRG-202
#[test]
fn frg_202_the_hits_come_from_the_snapshot_open_the_forge_window_and_the_rows_of_the_server_follow_the_local_ones() {
    let _g = global();
    index::install(Some(Arc::new(snapshot_with_one_issue())));
    lock(remote()).clear();
    let search = own_search(ADDON, "Forges").unwrap();
    let hits = search.run_chosen("search crashes", 10, true);
    assert_eq!(hits.len(), 1);
    assert_eq!((hits[0].group, hits[0].title.as_str()), ("Forges", "ada/shale#12 Search crashes"));
    assert!(hits[0].detail.ends_with("ada/shale · ada") && hits[0].detail.starts_with('●'), "{:?}", hits[0].detail);
    let opens = hits[0].action.as_open_forge_item().expect("a pick opens the item in the forge window");
    assert_eq!((opens.r.clone(), opens.id.as_str()), (crate::forge::ForgeRef::new("home", "ada/shale", ItemKind::Issue), "12"));
    // the server answers for this text: its rows come after, and what the snapshot has is not listed twice
    let (generation, _) = {
        let mut r = lock(remote());
        // (the drawn view says what is asked, a run of the search does not: `remote_drive`)
        r.typed("search crashes", crate::scheduler::now());
        r.due(crate::scheduler::now() + search::PAUSE).expect("the text was typed to the remote search")
    };
    let known = RemoteRow::of("home", "ada/shale", ItemKind::Issue, item_in(&good_issue())).unwrap();
    let new = RemoteRow::of("home", "ada/shale", ItemKind::Pull, item_in(&forge_item("40", ForgeItemKind::Pull, "Found on the server", ""))).unwrap();
    assert!(lock(remote()).answered(generation, vec![known, new]));
    let hits = search.run_chosen("search crashes", 10, true);
    assert_eq!(hits.iter().map(|h| h.title.as_str()).collect::<Vec<_>>(), ["ada/shale#12 Search crashes", "ada/shale#40 Found on the server"]);
    assert_eq!(search.run_chosen("search crashes", 1, true).len(), 1, "the limit holds with the server's rows too");
    assert_eq!(search.run_chosen("other text", 10, true).iter().filter(|h| h.title.contains("server")).count(), 0, "an answer is for the text it was asked for");
    lock(remote()).clear();
    index::install(None);
}

fn answer_for(items: Vec<ForgeItem>) -> serde_json::Value {
    serde_json::to_value(ForgeListAnswer { items, ..ForgeListAnswer::default() }).unwrap()
}

fn accounts(ids: &[&str]) -> Vec<String> {
    ids.iter().map(|s| s.to_string()).collect()
}

// spec: FRG-202
#[test]
fn frg_202_the_server_is_asked_after_the_pause_one_account_at_a_time_and_its_rows_are_kept_for_the_text() {
    let _g = global();
    let link = RecordingLink::default();
    let t = Instant::now();
    drop(lock(job_cell()).take());
    {
        let mut r = lock(remote());
        r.clear();
        r.typed("shale search", t);
    }
    let late = crate::search_sources::late_hits();
    remote_tick(&link, &accounts(&["home", "work"]), t);
    assert!(link.sent(FORGE_SEARCH).is_empty(), "the pause is not over");
    assert!(remote_wake_in(t).is_some());
    remote_tick(&link, &accounts(&["home", "work"]), t + search::PAUSE);
    let sent = link.sent(FORGE_SEARCH);
    assert_eq!(sent.len(), 1, "one request, for the first account");
    assert_eq!((sent[0]["account"].as_str(), sent[0]["query"].as_str()), (Some("home"), Some("shale search")));
    remote_tick(&link, &accounts(&["home", "work"]), t + search::PAUSE * 2);
    assert_eq!(link.sent(FORGE_SEARCH).len(), 1, "at most one in flight");
    assert_eq!(remote_wake_in(t), Some(JOB_POLL), "a request is out and its answer wakes nobody: the window looks again");
    link.complete(0, Ok(answer_for(vec![forge_item("40", ForgeItemKind::Pull, "Found on the server", &format!("{HOST}/ada/shale/pulls/40"))])));
    remote_tick(&link, &accounts(&["home", "work"]), t + search::PAUSE * 3);
    let sent = link.sent(FORGE_SEARCH);
    assert_eq!((sent.len(), sent[1]["account"].as_str()), (2, Some("work")), "the answer is taken and the next account is asked");
    link.complete(1, Ok(answer_for(vec![])));
    remote_tick(&link, &accounts(&["home", "work"]), t + search::PAUSE * 4);
    assert_eq!(lock(remote()).rows_for("shale search").len(), 1);
    assert!(crate::search_sources::late_hits() > late, "the lists of the search are made again for the text");
    remote_tick(&link, &accounts(&["home", "work"]), t + search::PAUSE * 5);
    assert_eq!(link.sent(FORGE_SEARCH).len(), 2, "the same text is not asked twice");
    lock(remote()).clear();
}

// spec: FRG-202
#[test]
fn frg_202_an_answer_to_older_text_a_failure_and_no_account_cost_no_second_request_and_keep_no_rows() {
    let _g = global();
    let t = Instant::now();
    let reset = |text: &str| {
        drop(lock(job_cell()).take());
        let mut r = lock(remote());
        r.clear();
        r.typed(text, t);
    };
    // the person typed on while the request was in flight
    let link = RecordingLink::default();
    reset("first text");
    remote_tick(&link, &accounts(&["home", "work"]), t + search::PAUSE);
    lock(remote()).typed("second text", t + search::PAUSE);
    link.complete(0, Ok(answer_for(vec![forge_item("40", ForgeItemKind::Pull, "Stale", &format!("{HOST}/ada/shale/pulls/40"))])));
    remote_tick(&link, &accounts(&["home", "work"]), t + search::PAUSE * 2);
    assert_eq!(link.sent(FORGE_SEARCH).len(), 1, "the other account is not asked for text that is gone");
    assert!(lock(remote()).rows_for("first text").is_empty() && lock(remote()).rows_for("second text").is_empty());
    // a failing server is asked once
    let failing = RecordingLink::default();
    failing.fail_with(FORGE_SEARCH, "boom");
    reset("failing text");
    for n in 1..6 {
        remote_tick(&failing, &accounts(&["home"]), t + search::PAUSE * n);
    }
    assert_eq!(failing.sent(FORGE_SEARCH).len(), 1);
    assert!(lock(remote()).rows_for("failing text").is_empty() && !lock(remote()).in_flight());
    // an answer that is not an answer
    let odd = RecordingLink::default();
    odd.answer(FORGE_SEARCH, json!({"items": "no"}));
    reset("odd text");
    for n in 1..4 {
        remote_tick(&odd, &accounts(&["home"]), t + search::PAUSE * n);
    }
    assert_eq!(odd.sent(FORGE_SEARCH).len(), 1);
    assert!(lock(remote()).rows_for("odd text").is_empty());
    // no account to ask
    let none = RecordingLink::default();
    reset("lonely text");
    remote_tick(&none, &[], t + search::PAUSE);
    assert!(none.sent(FORGE_SEARCH).is_empty() && !lock(remote()).in_flight());
    lock(remote()).clear();
}

// spec: FRG-204, FRG-206
#[test]
fn frg_206_the_sources_are_registered_while_the_add_on_is_on_and_only_when_what_is_asked_for_changes() {
    let _g = global();
    crate::link_chip::this_is_the_window();
    let wanted = Wanted { on: true, prefix: Some("tqg".into()), chosen: None, label: "title".into() };
    sync_sources(&Wanted::default());
    sync_sources(&wanted);
    let registered = crate::link_prefix::context("tqg shale").map(|f| (f.owner, f.revision));
    assert_eq!(registered.as_ref().map(|r| r.0.as_str()), Some(ADDON));
    assert_eq!(completion::style(), LabelStyle::WithTitle);
    sync_sources(&wanted);
    assert_eq!(crate::link_prefix::context("tqg shale").map(|f| (f.owner, f.revision)), registered, "the same wish in the next frame registers nothing again");
    // another prefix chosen in Settings
    sync_sources(&Wanted { chosen: Some("tqh".into()), ..wanted.clone() });
    assert!(crate::link_prefix::context("tqg x").is_none() && crate::link_prefix::context("tqh x").is_some());
    // no manifest prefix: no completion, but the chips are there
    sync_sources(&Wanted { prefix: None, ..wanted.clone() });
    assert!(crate::link_prefix::context("tqg x").is_none() && crate::link_prefix::context("tqh x").is_none());
    index::install(Some(Arc::new(snapshot_with_one_issue())));
    assert!(crate::link_chip::chip(&format!("{HOST}/ada/shale/issues/12")).is_some());
    // off: nothing
    sync_sources(&Wanted::default());
    assert!(crate::link_chip::chip(&format!("{HOST}/ada/shale/issues/12")).is_none());
    assert_eq!(completion::style(), LabelStyle::Short);
    index::install(None);
}

/// A source of the search over everything for the forge add-on's [`ForgeSearch`], registered under the letter `j` (the real one is `g`, and the registry is shared by the tests).
fn registered_search() -> crate::registry::Key {
    use crate::search_sources::{Gate, SearchSource, Searches};
    static SEARCH: ForgeSearch = ForgeSearch { group: "Forges test" };
    let key = crate::registry::Key::new("forgetest", "items").unwrap();
    let src = SearchSource { key: key.clone(), group: "Forges test", word: "forgetest/items", prefix: 'j', prefix_setting: None, gate: Gate::Always, how: Searches::Addon(&SEARCH) };
    crate::search_sources::register_live(src).expect("the test's source registers");
    key
}

fn run_search(text: &str) -> Vec<crate::picker::Hit> {
    let found = crate::search_all::search_in(&crate::search_all::Snapshot::default(), None, None, None, &crate::search_all::Query::picker(text), &std::sync::atomic::AtomicBool::new(false)).expect("nothing cancels it");
    found.hits.into_iter().filter(|h| h.group == "Forges test").collect()
}

/// The view that is drawn in this frame says what is asked, as the picker and the sidebar do (`search_all::note_drawn`), and the tick of the window acts on it.
fn frame(link: &RecordingLink, ids: &[String], now: Instant, views: &[&str]) {
    for text in views {
        crate::search_all::note_drawn(crate::search_all::Query::picker(text));
    }
    remote_drive(link, ids, now, crate::search_sources::take_search_drawn());
}

fn reset() {
    drop(lock(job_cell()).take());
    lock(remote()).clear();
    let _ = crate::search_sources::take_search_drawn();
}

// spec: FRG-202, FRG-214
#[test]
fn frg_202_what_a_person_looks_for_goes_to_the_forge_only_after_the_prefix_chose_this_source() {
    let _g = global();
    index::install(Some(Arc::new(snapshot_with_one_issue())));
    let key = registered_search();
    let link = RecordingLink::default();
    let later = crate::scheduler::now() + Duration::from_secs(600);
    let ids = accounts(&["home"]);
    reset();
    // the plain search finds the entry of the snapshot and asks nobody: the link is asked 0 times
    assert_eq!(run_search("search crashes").len(), 1, "the local search stays in a plain search");
    frame(&link, &ids, later, &["search crashes"]);
    assert!(link.sent(FORGE_SEARCH).is_empty(), "a plain search never goes to a forge");
    assert!(remote_wake_in(crate::scheduler::now()).is_none());
    // with the prefix it is asked once
    assert_eq!(run_search("j: search crashes").len(), 1);
    frame(&link, &ids, crate::scheduler::now(), &["j: search crashes"]);
    frame(&link, &ids, later, &["j: search crashes"]);
    let sent = link.sent(FORGE_SEARCH);
    assert_eq!((sent.len(), sent[0]["query"].as_str()), (1, Some("search crashes")));
    // the answer is listed in a `j:` search and not in a plain one
    link.complete(0, Ok(answer_for(vec![forge_item("40", ForgeItemKind::Pull, "Found on the server", &format!("{HOST}/ada/shale/pulls/40"))])));
    frame(&link, &ids, later, &["j: search crashes"]);
    assert_eq!(run_search("j: search crashes").len(), 2, "the row of the server follows the local one");
    assert_eq!(run_search("search crashes").len(), 1, "a plain search shows no row of the server");
    assert_eq!(run_search("j: search crashes").len(), 2, "and running a plain search took nothing away");
    assert_eq!(link.sent(FORGE_SEARCH).len(), 1);
    assert!(crate::search_sources::unregister_live(&key));
    reset();
    index::install(None);
}

// spec: FRG-202, FRG-214
#[test]
fn frg_202_a_change_from_the_prefix_to_a_plain_search_and_a_closed_search_drop_what_waits() {
    let _g = global();
    index::install(Some(Arc::new(snapshot_with_one_issue())));
    let key = registered_search();
    let later = crate::scheduler::now() + Duration::from_secs(600);
    let ids = accounts(&["home"]);
    // typed with the prefix, then without it before the pause is over
    reset();
    let link = RecordingLink::default();
    frame(&link, &ids, crate::scheduler::now(), &["j: search crashes"]);
    assert!(remote_wake_in(crate::scheduler::now()).is_some(), "it waits for the pause");
    frame(&link, &ids, crate::scheduler::now(), &["search crashes"]);
    assert!(remote_wake_in(crate::scheduler::now()).is_none());
    frame(&link, &ids, later, &["search crashes"]);
    assert!(link.sent(FORGE_SEARCH).is_empty(), "the change dropped what waited");
    // the search was closed before the pause was over: no view is drawn
    reset();
    frame(&link, &ids, crate::scheduler::now(), &["j: search crashes"]);
    frame(&link, &ids, later, &[]);
    assert!(link.sent(FORGE_SEARCH).is_empty(), "nothing is asked after the search was closed");
    assert!(remote_wake_in(crate::scheduler::now()).is_none());
    // a request that was out when the search closed does not block the next search
    reset();
    frame(&link, &ids, crate::scheduler::now(), &["j: search crashes"]);
    frame(&link, &ids, later, &["j: search crashes"]);
    assert_eq!(link.sent(FORGE_SEARCH).len(), 1);
    frame(&link, &ids, later, &[]);
    frame(&link, &ids, later, &["j: other words"]);
    frame(&link, &ids, later + search::PAUSE * 2, &["j: other words"]);
    assert_eq!(link.sent(FORGE_SEARCH).len(), 2, "the dropped request is no longer in flight");
    assert!(crate::search_sources::unregister_live(&key));
    reset();
    index::install(None);
}

// spec: FRG-202, FRG-214
#[test]
fn frg_202_a_search_that_something_else_runs_changes_nothing_that_is_asked() {
    let _g = global();
    index::install(Some(Arc::new(snapshot_with_one_issue())));
    let key = registered_search();
    let link = RecordingLink::default();
    let later = crate::scheduler::now() + Duration::from_secs(600);
    let ids = accounts(&["home"]);
    reset();
    // no view is drawn: a saved query, the graph or a vocabulary request runs `search_within` with `g:x` and asks nothing
    let found = crate::search_all::search_within(
        &crate::search_all::Snapshot::default(),
        None,
        None,
        None,
        &crate::search_all::Query::picker("j: x words"),
        &std::sync::atomic::AtomicBool::new(false),
        crate::search_all::matcher::Budget::standard(),
    );
    assert!(found.is_some());
    remote_drive(&link, &ids, later, crate::search_sources::take_search_drawn());
    assert!(link.sent(FORGE_SEARCH).is_empty() && remote_wake_in(crate::scheduler::now()).is_none());
    // a text that waits is not disturbed by such a run, nor by plain ones
    frame(&link, &ids, crate::scheduler::now(), &["j: search crashes"]);
    run_search("j: another words");
    run_search("plain words");
    assert_eq!(lock(remote()).current_text(), "search crashes");
    frame(&link, &ids, later, &["j: search crashes"]);
    let sent = link.sent(FORGE_SEARCH);
    assert_eq!((sent.len(), sent[0]["query"].as_str()), (1, Some("search crashes")));
    assert!(crate::search_sources::unregister_live(&key));
    reset();
    index::install(None);
}

/// Answers the request that is out, if any, as the forge would (an item), and returns how many were answered so far.
fn answer_out(link: &RecordingLink, answered: usize) -> usize {
    if link.sent(FORGE_SEARCH).len() > answered {
        link.complete(answered, Ok(answer_for(vec![forge_item("40", ForgeItemKind::Pull, "Found on the server", &format!("{HOST}/ada/shale/pulls/40"))])));
        return answered + 1;
    }
    answered
}

// spec: FRG-202, FRG-214
#[test]
fn frg_202_a_plain_sidebar_search_and_a_prefixed_picker_drawn_together_ask_once_whatever_lists_are_made_again() {
    let _g = global();
    index::install(Some(Arc::new(snapshot_with_one_issue())));
    let key = registered_search();
    let link = RecordingLink::default();
    let ids = accounts(&["home"]);
    reset();
    let dir = test_dir::TestDir::new("forge-drawn-together");
    std::fs::write(dir.join("A.md"), "search crashes\n").unwrap();
    let vault = crate::vault::Vault::open(&dir).unwrap();
    let posts = crate::social::post_index::PostIndex::in_memory();
    let ctx = crate::search_all::Ctx { vault: &vault, mail: None, posts: &posts, chat: None };
    let cfg = crate::search_sources::SearchConfig::default();
    let mut worker = crate::search_all::SearchWorker::default();
    let mut picker = crate::picker::Picker::new(crate::picker::Source::Everything);
    picker.query = "j: search crashes".into();
    let base = crate::scheduler::now();
    let mut answered = 0;
    for round in 1..=50u32 {
        // every frame: the picker draws through its real refresh, the sidebar says what it draws, and each view runs its list again after a late hit
        picker.refresh(&ctx, &mut worker, false, &cfg);
        crate::search_all::note_drawn(crate::search_all::Query::sidebar("search crashes"));
        run_search("search crashes");
        run_search("j: search crashes");
        remote_drive(&link, &ids, base + search::PAUSE * 10 * round, crate::search_sources::take_search_drawn());
        answered = answer_out(&link, answered);
    }
    assert_eq!(link.sent(FORGE_SEARCH).len(), 1, "one request for the one account in fifty rounds of lists made again, the pause passing in each");
    // two different `g:` texts drawn together: the last view drawn wins, and the count stays bounded
    reset();
    let two = RecordingLink::default();
    let mut answered = 0;
    for round in 1..=50u32 {
        crate::search_all::note_drawn(crate::search_all::Query::picker("j: first words"));
        crate::search_all::note_drawn(crate::search_all::Query::sidebar("j: second words"));
        run_search("j: first words");
        run_search("j: second words");
        remote_drive(&two, &ids, base + search::PAUSE * 10 * round, crate::search_sources::take_search_drawn());
        answered = answer_out(&two, answered);
    }
    let asked: Vec<String> = two.sent(FORGE_SEARCH).iter().filter_map(|p| p["query"].as_str().map(str::to_string)).collect();
    assert_eq!(asked, ["second words"], "the text of the view drawn last, once, and the other one is never asked");
    assert!(crate::search_sources::unregister_live(&key));
    reset();
    index::install(None);
}
