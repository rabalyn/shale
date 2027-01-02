//! The suite `kitchenowl_env` (DEV-243, KOW-012 to KOW-026): the add-on's own code, in this process, against the real KitchenOwl 0.9.1 of
//! `tests/kitchenowl-env/`. Run by `.forgejo/scripts/env-tests.sh` (suite `kitchenowl_env`), or by hand:
//!
//! ```sh
//! tests/kitchenowl-env/kitchenowl-env.sh up
//! cargo test -p shale-addon-kitchenowl --test env -- --ignored kitchenowl_env --test-threads=1
//! tests/kitchenowl-env/kitchenowl-env.sh reset
//! ```
//!
//! The host is a stand-in: `http/request` goes through a `curl` process to `http://127.0.0.1:18145` only, as `GET` or in one of the
//! writing forms of the add-on's manifest and in no other way, with the token of the account on `curl`'s standard input (never an
//! argument, never printed). The tokens come from the stack's `.work/tokens.env`.
//! A missing tokens file or a stack that does not answer is a failure that names the command, never a skip. The expected values are
//! those of `tests/kitchenowl-env/seed_kitchenowl.py`. Reading changes nothing: one case compares what the server answers before and
//! after. The cases of writing (KOW-024 to KOW-026) come last by their names and put back what they changed.

use base64::Engine as _;
use serde_json::{json, Value};
use shale_addon_kitchenowl::net::Net;
use shale_addon_kitchenowl::server::KitchenOwlService;
use shale_addon_kitchenowl::version::HEALTH;
use shale_addon_kitchenowl::MANIFEST;
use shale_addon_sdk::threaded::Handled;
use shale_source_protocol::framing::{RpcError, INTERNAL_ERROR, INVALID_PARAMS};
use shale_source_protocol::{methods, EntryState, HttpRequest, HttpResponse, InvokeParams, ListContent, ListEntry};
use shale_source_protocol::{ChangeOp, ListChange, ListValue, ListsLooked, ListsReason, ListsWritten, ValueState, LISTS_LOOK, LISTS_WRITE};
use shale_source_protocol::{ListsOverview, ListsRead, LISTS_OVERVIEW, LISTS_READ};
use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::Mutex;

/// The only server the stand-in talks to.
const URL: &str = "http://127.0.0.1:18145";
/// The names of the households (seed).
const HOME: &str = "Home of Anna and Ben";
const ALLOTMENT: &str = "Allotment";
/// The longest one request may take: a hang guard, never a timing.
const MAX_SECONDS: &str = "60";
const START: &str = "start the stack first: tests/kitchenowl-env/kitchenowl-env.sh up";

/// The host stand-in: the answers of the stack, with the token of each account, and a log of what was asked.
struct StackNet {
    tokens: BTreeMap<&'static str, String>,
    asked: Mutex<Vec<String>>,
    /// The writing requests of the add-on: method, path and body.
    written: Mutex<Vec<(String, String, Value)>>,
}

/// Whether the manifest has a writing form for `method` and `path` (EXT-593): `{id}` is one whole number.
fn is_writing_form(method: &str, path: &str) -> bool {
    let manifest: Value = toml::from_str(MANIFEST).expect("manifest.toml");
    let forms = manifest["shared_lists"]["write"].as_array().expect("writing forms");
    let number = |s: &str| !s.is_empty() && !s.starts_with('0') && s.bytes().all(|b| b.is_ascii_digit());
    forms.iter().any(|form| {
        let wanted: Vec<&str> = form["path"].as_str().expect("path").split('/').collect();
        let given: Vec<&str> = path.split('/').collect();
        form["method"].as_str() == Some(method) && wanted.len() == given.len() && wanted.iter().zip(&given).all(|(w, g)| w == g || (*w == "{id}" && number(g)))
    })
}

impl StackNet {
    /// One `GET` with the token of `account`: the status and the body.
    fn get(&self, account: &str, url: &str) -> Result<(u16, Vec<u8>), RpcError> {
        self.send(account, "GET", url, None)
    }

    /// One request with the token of `account`: the status and the body.
    fn send(&self, account: &str, method: &str, url: &str, body: Option<&str>) -> Result<(u16, Vec<u8>), RpcError> {
        if !url.strip_prefix(URL).is_some_and(|rest| rest.starts_with('/')) {
            return Err(RpcError::new(INVALID_PARAMS, "the account may connect to the test stack only"));
        }
        let token = self.tokens.get(account).ok_or_else(|| RpcError::new(INVALID_PARAMS, "the host has no account of this name"))?;
        if [url, token.as_str()].iter().any(|t| t.contains(['"', '\\', '\r', '\n'])) {
            return Err(RpcError::new(INVALID_PARAMS, "an address or token with a quote or a line break is refused"));
        }
        let mut config = format!("url = \"{url}\"\nrequest = \"{method}\"\nheader = \"Accept: application/json\"\nheader = \"Authorization: Bearer {token}\"\n");
        if let Some(body) = body {
            if body.contains(['\r', '\n']) {
                return Err(RpcError::new(INVALID_PARAMS, "a body with a line break is refused"));
            }
            let quoted = body.replace('\\', "\\\\").replace('"', "\\\"");
            config.push_str(&format!("header = \"Content-Type: application/json\"\ndata-raw = \"{quoted}\"\n"));
        }
        // `-q` first: no `.curlrc`; no proxy; the status after the body; the config, with the token, on standard input
        let mut child = Command::new("curl")
            .args(["-q", "-sS", "-g", "--noproxy", "*", "--max-time", MAX_SECONDS, "--proto", "=http", "-w", "\n%{http_code}", "-K", "-"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| RpcError::new(INTERNAL_ERROR, format!("curl could not be started: {e}")))?;
        let mut stdin = child.stdin.take().ok_or_else(|| RpcError::new(INTERNAL_ERROR, "curl has no standard input"))?;
        stdin.write_all(config.as_bytes()).map_err(|e| RpcError::new(INTERNAL_ERROR, format!("the request could not be handed to curl: {e}")))?;
        drop(stdin);
        let out = child.wait_with_output().map_err(|e| RpcError::new(INTERNAL_ERROR, format!("curl did not end: {e}")))?;
        if !out.status.success() {
            let said = String::from_utf8_lossy(&out.stderr);
            return Err(RpcError::new(INTERNAL_ERROR, format!("could not connect to the server ({})", said.lines().next().unwrap_or("").trim())));
        }
        let at = out.stdout.iter().rposition(|&b| b == b'\n').ok_or_else(|| RpcError::new(INTERNAL_ERROR, "curl gave no status"))?;
        let status = String::from_utf8_lossy(&out.stdout[at + 1..]).trim().parse::<u16>().map_err(|_| RpcError::new(INTERNAL_ERROR, "curl gave no status"))?;
        Ok((status, out.stdout[..at].to_vec()))
    }

    /// The JSON of `/api/<tail>`, asked by the test itself and not counted as asked by the add-on.
    fn raw(&self, account: &str, tail: &str) -> Value {
        let (status, body) = self.get(account, &format!("{URL}/api/{tail}")).unwrap_or_else(|e| panic!("{}; {START}", e.message));
        assert_eq!(status, 200, "GET {tail} as {account}; {START}");
        serde_json::from_slice(&body).unwrap_or_else(|_| panic!("GET {tail} is not JSON"))
    }
}

impl Net for StackNet {
    fn http(&self, request: &HttpRequest) -> Result<HttpResponse, RpcError> {
        let path = request.url.strip_prefix(URL).unwrap_or(&request.url).to_string();
        let writing = is_writing_form(&request.method, &path) && request.body.is_some();
        let reading = request.method == "GET" && request.body.is_none();
        if !(reading || writing) || request.follow {
            return Err(RpcError::new(INVALID_PARAMS, "only a GET or a writing form of the manifest, following nothing, is let through"));
        }
        match &request.body {
            Some(body) => self.written.lock().unwrap().push((request.method.clone(), path, serde_json::from_str(body).expect("a JSON body"))),
            None => self.asked.lock().unwrap().push(path),
        }
        let (status, body) = self.send(&request.account, &request.method, &request.url, request.body.as_deref())?;
        let body_base64 = base64::engine::general_purpose::STANDARD.encode(body);
        Ok(HttpResponse { status, headers: Vec::new(), body_base64, blob: None, large: None, tail_of: None })
    }
}

/// The stack as the seed made it: the stand-in, the ids and an add-on that has not been told of any account.
struct Stack {
    net: StackNet,
    ids: BTreeMap<String, u64>,
    service: KitchenOwlService,
}

impl Stack {
    /// Reads the tokens file and checks that the stack answers; nothing is skipped.
    fn load() -> Stack {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..").join("..").join("tests").join("kitchenowl-env").join(".work").join("tokens.env");
        let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}; {START}", path.display()));
        let values: BTreeMap<&str, &str> = text.lines().filter_map(|l| l.split_once('=')).collect();
        let value = |name: &str| values.get(name).unwrap_or_else(|| panic!("{name} is not in {}; {START}", path.display())).trim().to_string();
        let tokens = [("anna", "KITCHENOWL_ANNA"), ("dana", "KITCHENOWL_DANA"), ("revoked", "KITCHENOWL_REVOKED")];
        let tokens = tokens.iter().map(|(account, name)| (*account, value(name))).collect();
        let ids = ["ID_HOME", "ID_ALLOTMENT", "ID_GROCERIES", "ID_HARDWARE", "ID_SEEDS"];
        let ids = ids.iter().map(|name| (name.to_string(), value(name).parse::<u64>().unwrap_or_else(|_| panic!("{name} is no number")))).collect();
        let stack = Stack { net: StackNet { tokens, asked: Mutex::new(Vec::new()), written: Mutex::new(Vec::new()) }, ids, service: KitchenOwlService::default() };
        stack.net.raw("anna", HEALTH);
        stack
    }

    fn id(&self, name: &str) -> u64 {
        self.ids[name]
    }

    /// The id of a list as the add-on names it: its household and its number.
    fn list(&self, household: &str, list: &str) -> String {
        format!("{}.{}", self.id(household), self.id(list))
    }

    fn call(&self, method: &str, params: Value) -> Value {
        match self.service.dispatch(&self.net, method, params) {
            Handled::Answer(answer) => answer.unwrap_or_else(|e| panic!("{method}: {}", e.message)),
            _ => panic!("{method} got no answer"),
        }
    }

    fn invoke(&self, account: &str, action: &str) -> Value {
        let record = serde_json::from_value(json!({"name": "Home", "url": URL})).expect("a record");
        let params = InvokeParams { account: account.into(), action: action.into(), items: Vec::new(), params: Value::Null, record: Some(record) };
        self.call(methods::INVOKE, serde_json::to_value(params).expect("params"))
    }

    /// Tells the add-on of the account, as the host does before any request for lists.
    fn told(&self, account: &str) {
        self.invoke(account, "account");
    }

    fn overview(&self, account: &str) -> ListsOverview {
        self.told(account);
        serde_json::from_value(self.call(LISTS_OVERVIEW, json!({"account": account}))).expect("an overview")
    }

    fn read(&self, account: &str, lists: &[String]) -> ListsRead {
        self.told(account);
        serde_json::from_value(self.call(LISTS_READ, json!({"account": account, "lists": lists}))).expect("lists")
    }

    /// The content of one list, which must be there.
    fn content(&self, account: &str, list: String) -> ListContent {
        let mut read = self.read(account, std::slice::from_ref(&list));
        assert_eq!((read.failed, read.later.len(), read.lists.len()), (None, 0, 1), "{list}");
        let one = read.lists.remove(0);
        assert_eq!((one.id, one.failed), (list, None));
        one.content.expect("content")
    }

    /// The lines of "Check the account": their keys and values as they go to the host.
    fn check(&self, account: &str) -> Vec<(String, Value)> {
        let answer = self.invoke(account, "check");
        let lines = answer["lines"].as_array().expect("lines");
        lines.iter().map(|l| (l["key"].as_str().unwrap_or_default().to_string(), l["values"].clone())).collect()
    }

    /// The requests the add-on made since the last call.
    fn taken(&self) -> Vec<String> {
        std::mem::take(&mut self.net.asked.lock().unwrap())
    }

    /// The households of the account as the server itself lists them.
    fn households(&self, account: &str) -> Vec<(u64, String)> {
        let households = self.net.raw(account, "household");
        let households = households.as_array().expect("households");
        households.iter().map(|h| (h["id"].as_u64().expect("id"), h["name"].as_str().expect("name").to_string())).collect()
    }

    /// The list as the server itself answers it.
    fn server_list(&self, household: &str, list: &str) -> Value {
        let lists = self.net.raw("anna", &format!("household/{}/shoppinglist?recent_limit=20", self.id(household)));
        lists.as_array().expect("lists").iter().find(|l| l["id"].as_u64() == Some(self.id(list))).cloned().expect("the list of the seed")
    }
}

/// The entries of one state by their names, which the seed does not repeat.
fn entries(content: &ListContent, state: EntryState) -> BTreeMap<&str, &ListEntry> {
    let of_state: Vec<&ListEntry> = content.entries.iter().filter(|e| e.state == state).collect();
    let by_name: BTreeMap<&str, &ListEntry> = of_state.iter().map(|e| (e.name.as_str(), *e)).collect();
    assert_eq!(by_name.len(), of_state.len(), "a name twice");
    by_name
}

/// The amount as it goes to the host; `Null` for none.
fn amount(entry: &ListEntry) -> Value {
    serde_json::to_value(&entry.amount).expect("an amount")
}

/// The amount expected for a text of the seed: a number and a unit only where the whole text is one.
fn expected(raw: &str, number: Option<&str>, unit: Option<&str>) -> Value {
    if raw.is_empty() {
        return Value::Null;
    }
    let mut amount = json!({ "raw": raw });
    for (field, value) in [("number", number), ("unit", unit)] {
        if let Some(value) = value {
            amount[field] = json!(value);
        }
    }
    amount
}

/// Takes away when the server last saw a member: it notes that itself for whoever sends a request with a token.
fn without_last_seen(mut household: Value) -> Value {
    for member in household.get_mut("member").and_then(Value::as_array_mut).into_iter().flatten().filter_map(Value::as_object_mut) {
        member.remove("last_seen");
        member.remove("updated_at");
    }
    household
}

/// What the server holds of the households, lists, items and categories.
fn snapshot(stack: &Stack) -> Vec<Value> {
    let Value::Array(households) = stack.net.raw("anna", "household") else { panic!("the households are a list") };
    let mut held: Vec<Value> = households.into_iter().map(without_last_seen).collect();
    for (id, _) in stack.households("anna") {
        for tail in ["", "/shoppinglist?recent_limit=120", "/category", "/item"] {
            held.push(without_last_seen(stack.net.raw("anna", &format!("household/{id}{tail}"))));
        }
    }
    held
}

// spec: KOW-015, KOW-016
#[test]
#[ignore = "needs tests/kitchenowl-env/kitchenowl-env.sh up"]
fn kitchenowl_env_kow_015_check_says_the_version_whose_token_it_is_and_the_households() {
    let stack = Stack::load();
    let version = stack.net.raw("anna", HEALTH)["version"].clone();
    for (account, name, households) in [("anna", "Anna", vec![HOME, ALLOTMENT]), ("dana", "Dana", vec![ALLOTMENT])] {
        let said = stack.check(account);
        let keys: Vec<&str> = said.iter().map(|(k, _)| k.as_str()).collect();
        assert_eq!(keys, ["check-version", "check-user", "check-households"], "{account}");
        assert_eq!(said[0].1["version"]["count"], version);
        assert_eq!(said[1].1["name"]["content"], name);
        let names: Vec<String> = stack.households(account).into_iter().map(|(_, n)| n).collect();
        assert_eq!(names.iter().map(String::as_str).collect::<BTreeSet<_>>(), households.into_iter().collect::<BTreeSet<_>>());
        assert_eq!(said[2].1["names"]["content"], names.join(", "));
    }
}

// spec: KOW-014
#[test]
#[ignore = "needs tests/kitchenowl-env/kitchenowl-env.sh up"]
fn kitchenowl_env_kow_014_a_revoked_token_is_refused_key() {
    let stack = Stack::load();
    let overview = stack.overview("revoked");
    assert_eq!((overview.groups.len(), overview.failed.map(|f| f.reason)), (0, Some(ListsReason::RefusedKey)));
    let read = stack.read("revoked", &[stack.list("ID_HOME", "ID_GROCERIES")]);
    assert_eq!((read.lists.len(), read.failed.map(|f| f.reason)), (0, Some(ListsReason::RefusedKey)));
    let said = stack.check("revoked");
    assert_eq!(said.last().map(|(k, _)| k.as_str()), Some("check-refused"));
    assert!(said.iter().all(|(k, _)| k != "check-user"), "a revoked token belongs to nobody");
}

// spec: KOW-017
#[test]
#[ignore = "needs tests/kitchenowl-env/kitchenowl-env.sh up"]
fn kitchenowl_env_kow_017_the_overview_has_the_households_and_lists_in_the_servers_order() {
    let stack = Stack::load();
    for (account, households) in [("anna", 2), ("dana", 1)] {
        let overview = stack.overview(account);
        let server = stack.households(account);
        assert_eq!((overview.failed, server.len()), (None, households), "{account}");
        let groups: Vec<(String, String)> = overview.groups.iter().map(|g| (g.id.clone(), g.name.clone())).collect();
        assert_eq!(groups, server.iter().map(|(id, name)| (id.to_string(), name.clone())).collect::<Vec<_>>());
        for group in &overview.groups {
            assert_eq!(group.failed, None);
            let lists: Vec<(String, &str)> = group.lists.iter().map(|l| (l.id.clone(), l.name.as_str())).collect();
            let wanted = if group.name == HOME { vec![(stack.list("ID_HOME", "ID_GROCERIES"), "Groceries"), (stack.list("ID_HOME", "ID_HARDWARE"), "Hardware store")] } else { vec![(stack.list("ID_ALLOTMENT", "ID_SEEDS"), "Seeds")] };
            assert_eq!(lists, wanted, "{}", group.name);
        }
        // health, the households, and one request for each household
        assert_eq!(stack.taken().len(), 2 + households, "{account}");
    }
}

// spec: KOW-018, KOW-019
#[test]
#[ignore = "needs tests/kitchenowl-env/kitchenowl-env.sh up"]
fn kitchenowl_env_kow_019_groceries_has_each_entry_with_its_amount_and_who_added_it() {
    let stack = Stack::load();
    stack.overview("anna");
    let content = stack.content("anna", stack.list("ID_HOME", "ID_GROCERIES"));
    assert_eq!(content.more, 0);
    let open = entries(&content, EntryState::Open);
    let wanted = [
        ("Milk", expected("2 l", Some("2"), Some("l"))),
        ("Cream", expected("0.5 l", Some("0.5"), Some("l"))),
        ("Yogurt", expected("0,5 l", Some("0.5"), Some("l"))),
        ("Eggs", expected("6", Some("6"), None)),
        ("Flour", expected("500 g", Some("500"), Some("g"))),
        ("Salad", expected("a handful", None, None)),
        ("Butter", expected("", None, None)),
        ("K\u{e4}sebr\u{f6}tchen", expected("4", Some("4"), None)),
        ("Birthday candles", expected("12", Some("12"), None)),
        ("Compost bags", expected("1 roll", None, None)),
        ("Moon dust", expected("a pinch", None, None)),
        ("Coffee", expected("1 pack", None, None)),
    ];
    assert_eq!(open.keys().copied().collect::<BTreeSet<_>>(), wanted.iter().map(|(n, _)| *n).collect::<BTreeSet<_>>());
    for (name, wanted) in wanted {
        let entry = open[name];
        assert_eq!(amount(entry), wanted, "{name}");
        assert_eq!(entry.added_by.as_deref(), Some(if name == "Coffee" { "Ben" } else { "Anna" }), "{name}");
        assert!(entry.added_at.is_some() && entry.done_at.is_none(), "{name}");
    }
}

// spec: KOW-018
#[test]
#[ignore = "needs tests/kitchenowl-env/kitchenowl-env.sh up"]
fn kitchenowl_env_kow_018_recently_bought_things_are_done_with_the_amount_they_had() {
    let stack = Stack::load();
    stack.overview("anna");
    let content = stack.content("anna", stack.list("ID_HOME", "ID_GROCERIES"));
    let done = entries(&content, EntryState::Done);
    assert!(done.len() <= 20);
    assert_eq!(done.keys().copied().collect::<Vec<_>>(), ["Bananas", "Bread", "Cheese", "Tomatoes"]);
    for (name, entry) in done {
        assert_eq!(amount(entry), expected("1", Some("1"), None), "{name}");
        assert!(entry.added_by.is_none() && entry.added_at.is_none() && entry.done_at.is_none(), "{name}");
    }
}

/// The categories of a household by the server, as `(ordering, id, name)`.
fn categories(stack: &Stack, household: &str) -> Vec<(u64, u64, String)> {
    let categories = stack.net.raw("anna", &format!("household/{}/category", stack.id(household)));
    let categories = categories.as_array().expect("categories");
    let one = |c: &Value| (c["ordering"].as_u64().unwrap_or(u64::MAX), c["id"].as_u64().expect("id"), c["name"].as_str().expect("name").to_string());
    categories.iter().map(one).collect()
}

// spec: KOW-018, KOW-020
#[test]
#[ignore = "needs tests/kitchenowl-env/kitchenowl-env.sh up"]
fn kitchenowl_env_kow_020_sections_and_picture_names_are_the_servers() {
    let stack = Stack::load();
    stack.overview("anna");
    let content = stack.content("anna", stack.list("ID_HOME", "ID_GROCERIES"));
    let open = entries(&content, EntryState::Open);
    // the names the seed gave, kept letter for letter, also one that no client knows
    assert_eq!(open["Compost bags"].picture.as_deref(), Some("trash_bag"));
    assert_eq!(open["Moon dust"].picture.as_deref(), Some("zz_unknown"));
    assert_eq!(open["Compost bags"].section, None);
    let mut categories = categories(&stack, "ID_HOME");
    let first_by_name = categories.iter().min_by(|a, b| a.2.cmp(&b.2)).expect("a category").1;
    assert_eq!(open["Moon dust"].section, Some(first_by_name.to_string()));

    let server = stack.server_list("ID_HOME", "ID_GROCERIES");
    for item in server["items"].as_array().expect("items") {
        let entry = content.entries.iter().find(|e| item["id"].as_u64().is_some_and(|id| e.id == id.to_string())).expect("every item of the server");
        assert_eq!(entry.picture.as_deref(), item["icon"].as_str().filter(|i| !i.is_empty()), "{}", entry.name);
        assert_eq!(entry.section, item["category"]["id"].as_u64().map(|id| id.to_string()), "{}", entry.name);
    }
    // the sections are the categories used, in the household's order
    let used: BTreeSet<&str> = content.entries.iter().filter_map(|e| e.section.as_deref()).collect();
    categories.retain(|c| used.contains(c.1.to_string().as_str()));
    categories.sort();
    let sections: Vec<&str> = content.sections.iter().map(|s| s.id.as_str()).collect();
    assert_eq!(sections, categories.iter().map(|c| c.1.to_string()).collect::<Vec<_>>());
}

// spec: KOW-018, KOW-019
#[test]
#[ignore = "needs tests/kitchenowl-env/kitchenowl-env.sh up"]
fn kitchenowl_env_kow_019_small_lists_keep_texts_that_are_no_number() {
    let stack = Stack::load();
    let hardware = [("Screws", "4 x 40 mm", None), ("Wood glue", "", None), ("Sandpaper", "grit 120", None), ("Light bulb", "E27", None)];
    let seeds = [("Radish seeds", "2 packs", None), ("Basil seeds", "", None), ("Pumpkin seeds (Hokkaido)", "6", Some("6")), ("Twine", "1 roll", None)];
    for (account, list, by, wanted) in [("anna", stack.list("ID_HOME", "ID_HARDWARE"), "Anna", hardware), ("dana", stack.list("ID_ALLOTMENT", "ID_SEEDS"), "Dana", seeds)] {
        let content = stack.content(account, list);
        let open = entries(&content, EntryState::Open);
        assert_eq!((content.entries.len(), content.more), (wanted.len(), 0), "{account}");
        for (name, raw, number) in wanted {
            assert_eq!(amount(open[name]), expected(raw, number, None), "{name}");
            assert_eq!(open[name].added_by.as_deref(), Some(by), "{name}");
        }
    }
}

// spec: KOW-023
#[test]
#[ignore = "needs tests/kitchenowl-env/kitchenowl-env.sh up"]
fn kitchenowl_env_kow_023_a_household_the_person_is_not_in_is_gone() {
    let stack = Stack::load();
    // what the rule relies on: the household itself answers with a public part without members, its lists with 403
    assert!(stack.net.raw("dana", &format!("household/{}", stack.id("ID_HOME")))["member"].is_null());
    let lists = format!("{URL}/api/household/{}/shoppinglist", stack.id("ID_HOME"));
    assert_eq!(stack.net.get("dana", &lists).expect("an answer").0, 403);

    let overview = stack.overview("dana");
    assert_eq!(overview.groups.iter().map(|g| g.name.as_str()).collect::<Vec<_>>(), [ALLOTMENT]);
    let gone = [stack.list("ID_HOME", "ID_GROCERIES"), format!("{}.999999", stack.id("ID_ALLOTMENT"))];
    let asked = [gone[0].clone(), gone[1].clone(), stack.list("ID_ALLOTMENT", "ID_SEEDS")];
    let read = stack.read("dana", &asked);
    assert_eq!((read.failed, read.lists.len()), (None, 3));
    for (list, id) in read.lists.iter().zip(&gone) {
        assert_eq!((&list.id, list.failed.as_ref().map(|f| &f.reason), &list.content), (id, Some(&ListsReason::Gone), &None));
    }
    assert!(read.lists[2].content.is_some(), "the other household is still read");
}

// spec: KOW-017
#[test]
#[ignore = "needs tests/kitchenowl-env/kitchenowl-env.sh up"]
fn kitchenowl_env_kow_017_a_reading_asks_once_for_each_household_however_many_entries() {
    let stack = Stack::load();
    let groceries = stack.list("ID_HOME", "ID_GROCERIES");
    let hardware = stack.list("ID_HOME", "ID_HARDWARE");
    let seeds = stack.list("ID_ALLOTMENT", "ID_SEEDS");
    let of = |household: &str| format!("/api/household/{}/shoppinglist?recent_limit=20", stack.id(household));

    // with nothing known yet: the version, the household's lists, and once the people for who added an entry
    stack.content("anna", groceries.clone());
    assert_eq!(stack.taken(), [format!("/api/{HEALTH}"), of("ID_HOME"), "/api/household".to_string()]);
    let many = stack.content("anna", groceries.clone()).entries.len();
    assert_eq!(stack.taken(), [of("ID_HOME")]);
    let few = stack.content("anna", hardware.clone()).entries.len();
    assert_eq!(stack.taken(), [of("ID_HOME")]);
    assert!(many >= 4 * few, "{many} and {few} entries");
    assert_eq!(stack.read("anna", &[groceries.clone(), hardware]).lists.len(), 2);
    assert_eq!(stack.taken(), [of("ID_HOME")]);
    assert_eq!(stack.read("anna", &[groceries, seeds]).lists.len(), 2);
    assert_eq!(stack.taken(), [of("ID_HOME"), of("ID_ALLOTMENT")]);
}

// spec: KOW-012
#[test]
#[ignore = "needs tests/kitchenowl-env/kitchenowl-env.sh up"]
fn kitchenowl_env_kow_012_after_every_reading_the_server_holds_what_it_held() {
    let stack = Stack::load();
    let before = snapshot(&stack);
    for account in ["anna", "dana", "revoked"] {
        stack.check(account);
        stack.overview(account);
        let lists = [("ID_HOME", "ID_GROCERIES"), ("ID_HOME", "ID_HARDWARE"), ("ID_ALLOTMENT", "ID_SEEDS")];
        stack.read(account, &lists.map(|(h, l)| stack.list(h, l)));
    }
    assert!(!stack.taken().is_empty());
    assert!(before == snapshot(&stack), "what the server holds changed while the add-on read");
}

impl Stack {
    /// The writing requests the add-on made since the last call.
    fn written(&self) -> Vec<(String, String, Value)> {
        std::mem::take(&mut self.net.written.lock().unwrap())
    }

    fn write(&self, account: &str, change: &ListChange) -> ListsWritten {
        self.told(account);
        serde_json::from_value(self.call(LISTS_WRITE, json!({"account": account, "change": change}))).expect("an outcome")
    }

    fn look(&self, account: &str, change: &ListChange) -> ListsLooked {
        self.told(account);
        serde_json::from_value(self.call(LISTS_LOOK, json!({"account": account, "change": change}))).expect("a value")
    }

    /// The complete entry of `name` in the rows `key` of a list, as the server itself answers it.
    fn server_entry(&self, household: &str, list: &str, key: &str, name: &str) -> Value {
        let list = self.server_list(household, list);
        let row = list[key].as_array().expect("rows").iter().find(|r| r["name"] == name).cloned();
        row.unwrap_or_else(|| panic!("{name} is not in {key}"))
    }

    /// The items of a household, complete, as the server itself answers them.
    fn server_items(&self, household: &str) -> Vec<Value> {
        let items = self.net.raw("anna", &format!("household/{}/item", self.id(household)));
        items.as_array().expect("items").iter().cloned().map(without_times).collect()
    }
}

/// Takes away the times the server notes by itself.
fn without_times(mut row: Value) -> Value {
    if let Some(fields) = row.as_object_mut() {
        fields.remove("created_at");
        fields.remove("updated_at");
    }
    row
}

/// An entry without its times and its amount: what no change of the add-on may touch.
fn kept(row: Value) -> Value {
    let mut row = without_times(row);
    if let Some(fields) = row.as_object_mut() {
        fields.remove("description");
    }
    row
}

fn value(state: ValueState, amount: &str) -> ListValue {
    ListValue { state, amount: Some(amount.to_string()).filter(|a| !a.is_empty()) }
}

fn entry_change(op: ChangeOp, list: String, entry: &Value, seen: ListValue, wanted: ListValue) -> ListChange {
    ListChange { op, list, entry: Some(entry["id"].as_u64().expect("id").to_string()), name: None, seen, wanted, seen_added_at: None }
}

fn add_change(list: String, name: &str, amount: &str) -> ListChange {
    let seen = value(ValueState::Absent, "");
    ListChange { op: ChangeOp::Add, list, entry: None, name: Some(name.to_string()), seen, wanted: value(ValueState::Open, amount), seen_added_at: None }
}

// spec: KOW-007, KOW-024, KOW-025
#[test]
#[ignore = "needs tests/kitchenowl-env/kitchenowl-env.sh up"]
fn kitchenowl_env_kow_024_amount_tick_off_and_put_back_change_nothing_else_of_an_item() {
    let stack = Stack::load();
    let list = stack.list("ID_HOME", "ID_HARDWARE");
    let entry = |key: &str| stack.server_entry("ID_HOME", "ID_HARDWARE", key, "Screws");
    let before = entry("items");
    let items = stack.server_items("ID_HOME");
    let path = format!("/api/shoppinglist/{}", stack.id("ID_HARDWARE"));
    let id = before["id"].as_u64().expect("id");
    let old = value(ValueState::Open, "4 x 40 mm");
    let new = value(ValueState::Open, "5 x 50 mm \"long\"");

    let change = |op, seen: &ListValue, wanted: ListValue| entry_change(op, list.clone(), &before, seen.clone(), wanted);
    assert_eq!(stack.write("anna", &change(ChangeOp::Amount, &old, new.clone())), ListsWritten::Done { entry: None });
    assert_eq!(stack.written(), [("PUT".to_string(), format!("{path}/item/{id}"), json!({"description": "5 x 50 mm \"long\""}))]);
    let changed = entry("items");
    assert_eq!(changed["description"], "5 x 50 mm \"long\"");
    assert_eq!(kept(changed), kept(before.clone()));
    assert_eq!(stack.write("anna", &change(ChangeOp::Amount, &new, old.clone())), ListsWritten::Done { entry: None });
    stack.written();

    let done = value(ValueState::Done, "");
    assert_eq!(stack.write("anna", &change(ChangeOp::Done, &old, done.clone())), ListsWritten::Done { entry: None });
    let written = stack.written();
    assert_eq!((written.len(), written[0].0.as_str(), written[0].1.as_str()), (1, "DELETE", format!("{path}/item").as_str()));
    assert_eq!(written[0].2["item_id"], id);
    assert!(written[0].2["removed_at"].as_u64().is_some());
    assert_eq!(entry("recentItems")["description"], "4 x 40 mm");

    let ticked = value(ValueState::Done, "4 x 40 mm");
    assert_eq!(stack.write("anna", &change(ChangeOp::Reopen, &ticked, old.clone())), ListsWritten::Done { entry: None });
    let written = stack.written();
    assert_eq!(written, [("POST".to_string(), format!("{path}/add-item-by-name"), json!({"name": "Screws", "description": "4 x 40 mm"}))]);
    assert_eq!(without_times(entry("items")), without_times(before.clone()));
    assert_eq!(stack.server_items("ID_HOME"), items, "no item was made or changed");
}

// spec: KOW-004, KOW-006, KOW-025
#[test]
#[ignore = "needs tests/kitchenowl-env/kitchenowl-env.sh up"]
fn kitchenowl_env_kow_025_adding_doubles_nothing_and_overwrites_nothing() {
    let stack = Stack::load();
    let groceries = stack.list("ID_HOME", "ID_GROCERIES");
    let hardware = stack.list("ID_HOME", "ID_HARDWARE");
    let items = stack.server_items("ID_HOME");
    let rolls = stack.server_entry("ID_HOME", "ID_GROCERIES", "items", "K\u{e4}sebr\u{f6}tchen");
    assert!(matches!(stack.write("anna", &add_change(groceries.clone(), "kasebrotchen", "4")), ListsWritten::Done { entry: Some(_) }));
    assert!(matches!(stack.write("anna", &add_change(groceries.clone(), "MILK", "")), ListsWritten::Done { entry: Some(_) }));
    let other = stack.write("anna", &add_change(groceries.clone(), "kasebrotchen", "9"));
    assert_eq!(other, ListsWritten::Different { now: value(ValueState::Open, "4") });
    assert!(stack.written().is_empty());
    assert_eq!(without_times(stack.server_entry("ID_HOME", "ID_GROCERIES", "items", "K\u{e4}sebr\u{f6}tchen")), without_times(rolls));
    assert_eq!(stack.server_items("ID_HOME"), items);

    // a new thing: one item with its name and the amount, nothing else
    assert!(matches!(stack.write("anna", &add_change(hardware.clone(), "Cable ties", "10")), ListsWritten::Done { entry: Some(_) }));
    let path = format!("/api/shoppinglist/{}/add-item-by-name", stack.id("ID_HARDWARE"));
    assert_eq!(stack.written(), [("POST".to_string(), path, json!({"name": "Cable ties", "description": "10"}))]);
    let made = stack.server_entry("ID_HOME", "ID_HARDWARE", "items", "Cable ties");
    assert_eq!((made["description"].as_str(), made["icon"].as_str(), made["category"]["id"].as_u64()), (Some("10"), None, None));
    let again = stack.write("anna", &add_change(hardware, "cable ties", "20"));
    assert_eq!(again, ListsWritten::Different { now: value(ValueState::Open, "10") });
    assert!(stack.written().is_empty());
    assert_eq!(stack.server_items("ID_HOME").len(), items.len() + 1);
    // the test takes the item away again, which the add-on cannot
    let url = format!("{URL}/api/item/{}", made["id"].as_u64().expect("id"));
    assert_eq!(stack.net.send("anna", "DELETE", &url, None).expect("an answer").0, 200);
    assert_eq!(stack.server_items("ID_HOME"), items);
}

// spec: KOW-009, KOW-025, KOW-026
#[test]
#[ignore = "needs tests/kitchenowl-env/kitchenowl-env.sh up"]
fn kitchenowl_env_kow_026_stale_or_unwelcome_changes_write_nothing() {
    let stack = Stack::load();
    let before = snapshot(&stack);
    let groceries = stack.list("ID_HOME", "ID_GROCERIES");
    let milk = stack.server_entry("ID_HOME", "ID_GROCERIES", "items", "Milk");
    let stale = entry_change(ChangeOp::Done, groceries.clone(), &milk, value(ValueState::Open, "1 l"), value(ValueState::Done, ""));
    let now = value(ValueState::Open, "2 l");
    assert_eq!(stack.write("anna", &stale), ListsWritten::Different { now: now.clone() });
    assert_eq!(stack.look("anna", &stale).now, Some(now));

    let bananas = stack.server_entry("ID_HOME", "ID_GROCERIES", "recentItems", "Bananas");
    let late = entry_change(ChangeOp::Done, groceries.clone(), &bananas, value(ValueState::Open, "1"), value(ValueState::Done, ""));
    assert_eq!(stack.write("anna", &late), ListsWritten::Done { entry: None });
    assert_eq!(stack.look("anna", &late).now, Some(value(ValueState::Done, "1")));
    let unknown = add_change(groceries, "Glass marbles", "");
    assert_eq!(stack.look("anna", &unknown).now, Some(value(ValueState::Absent, "")));

    for (account, reason) in [("revoked", ListsReason::RefusedKey), ("dana", ListsReason::Gone)] {
        match stack.write(account, &stale) {
            ListsWritten::Refused { failed } => assert_eq!(failed.reason, reason, "{account}"),
            other => panic!("{account}: {other:?}"),
        }
    }
    assert!(stack.written().is_empty());
    assert!(before == snapshot(&stack), "something was written");
}

// spec: KOW-009
#[test]
#[ignore = "needs tests/kitchenowl-env/kitchenowl-env.sh up"]
fn kitchenowl_env_kow_026_time_of_adding_is_new_when_a_thing_is_added_again() {
    let stack = Stack::load();
    let items = stack.server_items("ID_HOME");
    let list = stack.list("ID_HOME", "ID_HARDWARE");
    let row = || stack.server_entry("ID_HOME", "ID_HARDWARE", "items", "Rubber bands");
    let tick = |row: &Value, amount: &str, seen_added_at: Option<String>| {
        let change = entry_change(ChangeOp::Done, list.clone(), row, value(ValueState::Open, amount), value(ValueState::Done, ""));
        ListChange { seen_added_at, ..change }
    };

    assert!(matches!(stack.write("anna", &add_change(list.clone(), "Rubber bands", "2")), ListsWritten::Done { entry: Some(_) }));
    let first = row();
    assert_eq!(stack.write("anna", &tick(&first, "2", None)), ListsWritten::Done { entry: None });
    assert!(matches!(stack.write("anna", &add_change(list.clone(), "Rubber bands", "2")), ListsWritten::Done { entry: Some(_) }));
    let again = row();
    assert_ne!(again["created_at"], first["created_at"], "adding again gives another time of adding");

    let change = entry_change(ChangeOp::Amount, list.clone(), &again, value(ValueState::Open, "2"), value(ValueState::Open, "3"));
    assert_eq!(stack.write("anna", &change), ListsWritten::Done { entry: None });
    assert_eq!(row()["created_at"], again["created_at"], "a change of the amount keeps the time of adding");
    let content = stack.content("anna", list.clone());
    let read = entries(&content, EntryState::Open)["Rubber bands"].added_at.clone();
    assert!(read.is_some());
    // what Shale sends after a change of its own and a reading is not refused
    assert_eq!(stack.write("anna", &tick(&again, "3", read)), ListsWritten::Done { entry: None });

    // the test takes the item away again, which the add-on cannot
    let url = format!("{URL}/api/item/{}", again["id"].as_u64().expect("id"));
    assert_eq!(stack.net.send("anna", "DELETE", &url, None).expect("an answer").0, 200);
    assert_eq!(stack.server_items("ID_HOME"), items);
}
