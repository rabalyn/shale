//! The real helper `shale-source-kitchenowl` behind the real host against the real KitchenOwl of `tests/kitchenowl-env/` (DEV-243, #1794): what
//! the window's source of shared lists shows, and that a change of the person reaches the server once and touches nothing else. The add-on's own
//! suite (`crates/shale-addon-kitchenowl/tests/env.rs`) has the behaviour of the server in detail; here is what only the whole way can show: the
//! broker's writing pass, the file of a change that waits, a connection that is gone and an answer that is lost.
//!
//! The clock is the test's own: it moves only while no request is out, so a pause is over at once and no answer is ever late.

use super::switch::{Switch, Way};
use super::{server, started, tokens, turn, unix_now, Started};
use crate::extension::app::testkit::{wait_for, waker};
use crate::extension::app::AddonsApp;
use crate::extension::chat::link::AddonLink;
use crate::extension::lists::{waiting_count, Link, Lists};
use crate::list_model::{Account, Ask, Content, Entry, Key, Source, State, Status, Why};
use serde_json::{json, Map, Value};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use test_dir::TestDir;

const ADDON: &str = "kitchenowl";
const UPSTREAM: &str = "127.0.0.1:18145";
const BASE: &str = "http://127.0.0.1:18145";
/// More than one answer of the broker holds in one piece (EXT-110).
const ONE_PIECE: usize = 512 * 1024;

/// The token of a person of the seed, or an id it wrote.
fn seeded(name: &str) -> String {
    tokens("kitchenowl-env").get(name).unwrap_or_else(|| panic!("the seed wrote no {name}")).clone()
}

/// A request of the test itself as `who` (`ANNA`, `BEN`), past the add-on and past any proxy.
fn api(who: &str, method: &str, path: &str, body: &Value) -> Value {
    let bearer = format!("Authorization: Bearer {}", seeded(&format!("KITCHENOWL_{who}")));
    let body = if body.is_null() { String::new() } else { body.to_string() };
    let (status, said) = server(method, &format!("{BASE}/api/{path}"), &[&bearer, "Content-Type: application/json"], &body);
    assert_eq!(status, 200, "{method} {path}: {}", String::from_utf8_lossy(&said));
    serde_json::from_slice(&said).expect("JSON")
}

fn read(path: &str) -> Value {
    api("ANNA", "GET", path, &Value::Null)
}

/// A household of Anna and Ben for one test, with one empty list and no items of a language. It is gone when the test ends, so the seed's
/// households stay as they are.
struct Household {
    id: u64,
    list: u64,
}

impl Household {
    fn new(name: &str) -> Household {
        let users = read("user/all");
        let ben = users.as_array().expect("users").iter().find(|u| u["username"] == "ben").expect("Ben")["id"].clone();
        let made = api("ANNA", "POST", "household", &json!({"name": name, "member": [ben]}));
        let id = made["id"].as_u64().expect("an id");
        // (from here on it is taken away again, whatever happens)
        let mut home = Household { id, list: 0 };
        home.list = read(&format!("household/{id}/shoppinglist"))[0]["id"].as_u64().expect("the list a new household has");
        home
    }

    /// The name the add-on gives the list.
    fn name_of_list(&self) -> String {
        format!("{}.{}", self.id, self.list)
    }

    /// Puts something on the list as `who`, as the official app does.
    fn put(&self, who: &str, name: &str, amount: &str) {
        api(who, "POST", &format!("shoppinglist/{}/add-item-by-name", self.list), &json!({"name": name, "description": amount}));
    }

    /// The rows `key` of the list (`items`, `recentItems`), without the times that the server notes by itself.
    fn rows(&self, key: &str) -> Vec<Value> {
        let lists = read(&format!("household/{}/shoppinglist?recent_limit=20", self.id));
        without_times(lists[0][key].clone())
    }

    fn row(&self, key: &str, name: &str) -> Value {
        self.rows(key).into_iter().find(|r| r["name"] == name).unwrap_or_else(|| panic!("{name} is not in {key}"))
    }

    fn items(&self) -> Vec<Value> {
        without_times(read(&format!("household/{}/item", self.id)))
    }
}

impl Drop for Household {
    fn drop(&mut self) {
        // (without a panic: the test may be failing already)
        let bearer = format!("Authorization: Bearer {}", seeded("KITCHENOWL_ANNA"));
        let url = format!("{BASE}/api/household/{}", self.id);
        let nobody = crate::http_curl::Account { url: url.clone(), username: String::new(), password: crate::secret::Secret::default() };
        // pattern-ok: cleans up on the test server; a failed clean-up is no failure of the test
        crate::http_curl::request_bytes("DELETE", &url, &[&bearer], "", &nobody, 1 << 20).ok();
    }
}

fn without_times(rows: Value) -> Vec<Value> {
    let Value::Array(mut rows) = rows else { panic!("rows are a list: {rows}") };
    for fields in rows.iter_mut().filter_map(Value::as_object_mut) {
        fields.remove("created_at");
        fields.remove("updated_at");
    }
    rows
}

/// A row without its amount: what no change of Shale may touch.
fn kept(mut row: Value) -> Value {
    row.as_object_mut().expect("a row").remove("description");
    row
}

/// The window with one account and one list in view.
struct Window {
    app: AddonsApp,
    link: Arc<AddonLink>,
    lists: Lists,
    key: Key,
    list: String,
    addons: Map<String, Value>,
    enabled: Vec<String>,
    data: PathBuf,
    now: i64,
    _dir: TestDir,
}

fn source(data: &std::path::Path, link: &Arc<AddonLink>) -> Lists {
    let link = Arc::clone(link);
    Lists::with_links(data.to_path_buf(), Box::new(move |_| Arc::clone(&link) as Arc<dyn Link>))
}

impl Drop for Window {
    fn drop(&mut self) {
        self.app.stop(ADDON);
    }
}

impl Window {
    fn new(url: &str, token: &str, list: &str) -> Window {
        let dir = TestDir::new("link-env-kitchenowl");
        let (data, vault) = (dir.join("data"), dir.join("vault"));
        std::fs::create_dir_all(&vault).expect("the vault folder");
        let Started { app, account, addons, enabled } = started(ADDON, &data, &vault, url, "token", token, &[]);
        let link = Arc::new(AddonLink::new(ADDON));
        let lists = source(&data, &link);
        let key = Key { addon: ADDON.to_string(), account };
        Window { app, link, lists, key, list: list.to_string(), addons, enabled, data, now: unix_now(), _dir: dir }
    }

    /// Shale is closed and opened again: only what is on the disk is left.
    fn reopened(&mut self) {
        // (the old one gives the lock of the changes that wait back before the next frame)
        self.lists = source(&self.data, &self.link);
    }

    /// One frame; whether a request is out.
    fn frame(&mut self) -> bool {
        self.app.tick(&self.enabled);
        self.app.serve_chat(&self.link, &self.enabled, &waker());
        self.lists.in_view(&self.key, std::slice::from_ref(&self.list));
        let wake = self.lists.tick(&self.app, &self.addons, &[], &self.enabled, self.now);
        // (a request that is out is looked after several times a second, a pause is counted in whole seconds)
        wake.is_some_and(|w| w < Duration::from_secs(1))
    }

    fn account(&self) -> Arc<Account> {
        self.lists.accounts(ADDON).into_iter().next().expect("the account")
    }

    /// Frames until no request is out and `done` holds.
    fn until(&mut self, what: &str, done: impl Fn(&Account) -> bool) -> Arc<Account> {
        wait_for(what, || {
            let out = self.frame();
            let there = !out && done(&self.account());
            self.now += i64::from(!out && !there);
            there
        });
        self.account()
    }

    fn content(&self) -> Option<Content> {
        content(&self.account(), &self.list).cloned()
    }

    fn entry(&self, name: &str) -> Entry {
        entry(&self.account(), &self.list, name).unwrap_or_else(|| panic!("{name} is not in the list")).clone()
    }

    fn ask(&mut self, ask: Ask) {
        let said = format!("{ask:?}");
        assert_eq!(self.lists.change(&self.key, ask), Ok(()), "{said}");
    }

    /// Frames until the server has every change and `name` is shown so, with nothing to say to the person.
    fn settled(&mut self, name: &str, state: State, amount: Option<&str>) {
        let list = self.list.clone();
        let account = self.until(&format!("{name} {state:?} {amount:?}"), |a| {
            let as_wanted = entry(a, &list, name).is_some_and(|e| e.state == state && raw(e) == amount && e.pending.is_none());
            a.waiting.changes.is_empty() && as_wanted
        });
        assert_eq!((&account.failed, account.waiting.notices.len()), (&None, 0), "{:?}", account.waiting.notices);
        assert_eq!(waiting_count(&self.data, ADDON, &self.key.account), Ok(0));
    }
}

fn content<'a>(account: &'a Account, list: &str) -> Option<&'a Content> {
    account.groups.iter().flat_map(|g| &g.lists).find(|l| l.id == list)?.content.as_ref()
}

fn entry<'a>(account: &'a Account, list: &str, name: &str) -> Option<&'a Entry> {
    content(account, list)?.entries.iter().find(|e| e.name == name)
}

fn raw(entry: &Entry) -> Option<&str> {
    entry.amount.as_ref().map(|a| a.raw.as_str())
}

fn writes(reached: &[String]) -> Vec<&str> {
    reached.iter().map(String::as_str).filter(|r| !r.starts_with("GET ")).collect()
}

// spec: DEV-243, KOW-017, KOW-018, KOW-019, KOW-021
#[test]
#[ignore = "needs tests/kitchenowl-env/kitchenowl-env.sh up"]
fn kow_017_the_window_shows_the_lists_of_the_server_and_a_refresh_asks_four_times() {
    let _turn = turn();
    let switch = Switch::start(UPSTREAM);
    let groceries = format!("{}.{}", seeded("ID_HOME"), seeded("ID_GROCERIES"));
    let mut window = Window::new(&switch.address(), &seeded("KITCHENOWL_ANNA"), &groceries);
    let account = window.until("the groceries", |a| content(a, &groceries).is_some());
    assert_eq!(account.failed, None);
    let groups: Vec<&str> = account.groups.iter().map(|g| g.name.as_str()).collect();
    assert_eq!(groups, ["Home of Anna and Ben", "Allotment"]);
    let milk = window.entry("Milk");
    assert_eq!((milk.state, raw(&milk), milk.added_by.as_deref()), (State::Open, Some("2 l"), Some("Anna")));
    assert_eq!(window.entry("Bananas").state, State::Done);
    assert!(window.lists.pack(ADDON).is_some(), "the pictures of the entries are in the package");

    let before = window.content();
    let read_at = account.read_at;
    switch.take();
    window.now += 1;
    window.lists.refresh(&window.key);
    window.until("the refresh", |a| a.read_at > read_at);
    let asked = switch.take();
    // the version, the households, and the lists of each of the two
    assert_eq!((asked.len(), writes(&asked).len()), (4, 0), "{asked:?}");
    assert_eq!(asked.iter().filter(|r| r.contains("/shoppinglist")).count(), 2, "{asked:?}");
    assert_eq!(window.content(), before);
}

// spec: DEV-243, KOW-014
#[test]
#[ignore = "needs tests/kitchenowl-env/kitchenowl-env.sh up"]
fn kow_014_a_revoked_token_is_said_and_nothing_is_shown() {
    let _turn = turn();
    let mut window = Window::new(BASE, &seeded("KITCHENOWL_REVOKED"), "1.1");
    let account = window.until("the refusal", |a| a.failed.is_some());
    assert_eq!((account.failed.clone(), account.groups.len()), (Some(Why::RefusedKey), 0));
}

// spec: DEV-243, KOW-007, KOW-024, KOW-025, EXT-593, EXT-600
#[test]
#[ignore = "needs tests/kitchenowl-env/kitchenowl-env.sh up"]
fn kow_024_each_change_of_the_person_reaches_the_server_once_and_can_be_taken_back() {
    let _turn = turn();
    let home = Household::new("Shale test of changes");
    // (a picture that this Shale does not know, as another client may have set it)
    api("BEN", "POST", &format!("household/{}/item", home.id), &json!({"name": "Paint", "icon": "zz_unknown"}));
    home.put("BEN", "Paint", "1 tin");
    let paint = home.row("items", "Paint");
    let switch = Switch::start(UPSTREAM);
    let mut window = Window::new(&switch.address(), &seeded("KITCHENOWL_ANNA"), &home.name_of_list());
    window.settled("Paint", State::Open, Some("1 tin"));
    let list = window.list.clone();
    let on_paint = window.entry("Paint").id;
    let path = format!("/api/shoppinglist/{}", home.list);
    switch.take();

    window.ask(Ask::Add { list: list.clone(), name: "Cable ties".into(), amount: Some("10".into()) });
    window.settled("Cable ties", State::Open, Some("10"));
    assert_eq!(writes(&switch.take()), [format!("POST {path}/add-item-by-name")]);
    assert_eq!(home.row("items", "Cable ties")["description"], "10");

    window.ask(Ask::Amount { list: list.clone(), entry: on_paint.clone(), amount: "2 tins".into(), seen: window.entry("Paint").shown() });
    window.settled("Paint", State::Open, Some("2 tins"));
    assert_eq!(writes(&switch.take()), [format!("PUT {path}/item/{on_paint}")]);
    let changed = home.row("items", "Paint");
    assert_eq!((changed["description"].as_str(), kept(changed.clone())), (Some("2 tins"), kept(paint.clone())));
    window.ask(Ask::Undo);
    window.settled("Paint", State::Open, Some("1 tin"));

    window.ask(Ask::Done { list: list.clone(), entry: on_paint.clone(), seen: window.entry("Paint").shown() });
    window.settled("Paint", State::Done, Some("1 tin"));
    assert_eq!(home.row("recentItems", "Paint")["description"], "1 tin");
    window.ask(Ask::Undo);
    window.settled("Paint", State::Open, Some("1 tin"));

    window.ask(Ask::Done { list: list.clone(), entry: on_paint.clone(), seen: window.entry("Paint").shown() });
    window.settled("Paint", State::Done, Some("1 tin"));
    window.ask(Ask::PutBack { list, entry: on_paint, seen: window.entry("Paint").shown() });
    window.settled("Paint", State::Open, Some("1 tin"));

    // (the server notes who put a thing back as the one who added it, for every client: Anna, no longer Ben)
    let mut put_back = paint.clone();
    assert_ne!(put_back["created_by"], read("user")["id"], "Ben added it");
    put_back["created_by"] = read("user")["id"].clone();
    assert_eq!(home.row("items", "Paint"), put_back, "the entry is what it was, its picture too");
    let names: Vec<Value> = home.items().into_iter().map(|i| i["name"].clone()).collect();
    assert_eq!(names.len(), 2, "no thing was made twice: {names:?}");
}

// spec: DEV-243, KOW-001, KOW-009, KOW-026
#[test]
#[ignore = "needs tests/kitchenowl-env/kitchenowl-env.sh up"]
fn kow_026_what_somebody_else_changed_meanwhile_is_shown_and_never_overwritten() {
    let _turn = turn();
    let home = Household::new("Shale test of two people");
    home.put("BEN", "Screws", "4 x 40 mm");
    let switch = Switch::start(UPSTREAM);
    let mut window = Window::new(&switch.address(), &seeded("KITCHENOWL_ANNA"), &home.name_of_list());
    window.settled("Screws", State::Open, Some("4 x 40 mm"));
    let (list, entry_id) = (window.list.clone(), window.entry("Screws").id);
    api("BEN", "PUT", &format!("shoppinglist/{}/item/{entry_id}", home.list), &json!({"description": "6 x 60 mm"}));
    switch.take();

    window.ask(Ask::Amount { list, entry: entry_id, amount: "5 x 50 mm".into(), seen: window.entry("Screws").shown() });
    let account = window.until("the value of now", |a| a.waiting.changes.iter().any(|c| matches!(c.status, Status::Different { .. })));
    let change = &account.waiting.changes[0];
    let Status::Different { now } = &change.status else { panic!("{:?}", change.status) };
    assert_eq!((now.state, now.amount.as_deref()), (Some(State::Open), Some("6 x 60 mm")));
    assert!(writes(&switch.take()).is_empty(), "nothing was written over Ben's amount");
    assert_eq!(home.row("items", "Screws")["description"], "6 x 60 mm");

    window.ask(Ask::KeepTheirs { change: change.id.clone() });
    window.settled("Screws", State::Open, Some("6 x 60 mm"));
    // what Ben adds comes with the next reading
    home.put("BEN", "Wood glue", "");
    window.lists.refresh(&window.key);
    window.settled("Wood glue", State::Open, None);
    assert!(writes(&switch.take()).is_empty());
}

// spec: DEV-243, KOW-010, EXT-598, EXT-599
#[test]
#[ignore = "needs tests/kitchenowl-env/kitchenowl-env.sh up"]
fn kow_010_a_change_without_a_connection_waits_over_a_restart_and_is_sent_once() {
    let _turn = turn();
    let home = Household::new("Shale test of waiting");
    home.put("ANNA", "Sandpaper", "grit 120");
    let switch = Switch::start(UPSTREAM);
    let mut window = Window::new(&switch.address(), &seeded("KITCHENOWL_ANNA"), &home.name_of_list());
    window.settled("Sandpaper", State::Open, Some("grit 120"));
    let (list, entry_id) = (window.list.clone(), window.entry("Sandpaper").id);
    switch.take();

    switch.set(Way::Down);
    window.ask(Ask::Done { list, entry: entry_id, seen: window.entry("Sandpaper").shown() });
    window.lists.refresh(&window.key);
    let account = window.until("the missing connection", |a| a.failed.is_some());
    assert_eq!(account.failed, Some(Why::Offline));
    let wanted = window.entry("Sandpaper").pending.expect("the change is shown on the entry").wanted;
    assert_eq!(wanted.state, Some(State::Done));
    window.reopened();
    let account = window.until("the change after the restart", |a| a.waiting.changes.len() == 1);
    assert_eq!(account.waiting.changes[0].name, "Sandpaper");
    assert!(switch.take().is_empty(), "nothing reached the server");
    assert_eq!(home.row("items", "Sandpaper")["description"], "grit 120");

    switch.set(Way::Through);
    window.settled("Sandpaper", State::Done, Some("grit 120"));
    assert_eq!(writes(&switch.take()), [format!("DELETE /api/shoppinglist/{}/item", home.list)]);
    assert!(home.rows("items").is_empty());
}

// spec: DEV-243, KOW-004, KOW-025, EXT-595, EXT-597
#[test]
#[ignore = "needs tests/kitchenowl-env/kitchenowl-env.sh up"]
fn kow_025_an_added_thing_whose_answer_is_lost_is_found_and_not_added_again() {
    let _turn = turn();
    let home = Household::new("Shale test of a lost answer");
    home.put("ANNA", "Light bulb", "E27");
    let switch = Switch::start(UPSTREAM);
    let mut window = Window::new(&switch.address(), &seeded("KITCHENOWL_ANNA"), &home.name_of_list());
    window.settled("Light bulb", State::Open, Some("E27"));
    switch.take();

    switch.set(Way::LoseWrites);
    window.ask(Ask::Add { list: window.list.clone(), name: "Cable ties".into(), amount: Some("10".into()) });
    window.settled("Cable ties", State::Open, Some("10"));
    assert_eq!(writes(&switch.take()), [format!("POST /api/shoppinglist/{}/add-item-by-name", home.list)]);
    assert_eq!((home.rows("items").len(), home.items().len()), (2, 2));
}

// spec: DEV-243, KOW-006, EXT-110
#[test]
#[ignore = "needs tests/kitchenowl-env/kitchenowl-env.sh up"]
fn kow_006_a_known_thing_of_a_household_with_very_many_is_found_and_not_made_twice() {
    let _turn = turn();
    let home = Household::new("Shale test of very many things");
    // (the server makes the things a new recipe names, all with one request)
    let ware = |n: usize| format!("Ware {n:04} {}", "of the long shelf ".repeat(6).trim_end());
    let things: Vec<Value> = (0..2000).map(|n| json!({"name": ware(n), "description": "", "optional": false})).collect();
    api("ANNA", "POST", &format!("household/{}/recipe", home.id), &json!({"name": "Everything", "description": "", "items": things}));
    let items = home.items();
    let size = read(&format!("household/{}/item", home.id)).to_string().len();
    assert!(items.len() == 2000 && size > ONE_PIECE, "{} things in {size} bytes", items.len());
    home.put("ANNA", "Light bulb", "E27");
    let mut window = Window::new(BASE, &seeded("KITCHENOWL_ANNA"), &home.name_of_list());
    window.settled("Light bulb", State::Open, Some("E27"));

    window.ask(Ask::Add { list: window.list.clone(), name: ware(1999).to_uppercase(), amount: Some("3".into()) });
    window.settled(&ware(1999), State::Open, Some("3"));
    assert_eq!(home.row("items", &ware(1999))["description"], "3");
    assert_eq!(home.items().len(), 2001, "the known thing was taken, no other was made");
}
