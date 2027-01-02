//! A pretend KitchenOwl for the tests, seen as the helper sees it: the host's `http/request`. It answers the health address, the
//! profile, the households, their items and shopping lists with made-up people and takes the three writing requests as the real server
//! was seen to: putting an item on a list that is on it already answers "ok" and drops the amount, a name in other case finds the item,
//! a name without its accents makes a second one, and a late tick-off removes the entry again. It can answer anything else instead and
//! keeps every request.

use crate::account::AccountConfig;
use crate::net::Net;
use crate::version::HEALTH;
use base64::Engine as _;
use serde_json::{json, Value};
use shale_addon_sdk::testing::KeptAnswers;
use shale_source_protocol::framing::{RpcError, INTERNAL_ERROR};
use shale_source_protocol::{AccountRecord, HttpChunk, HttpRead, HttpRequest, HttpResponse};
use std::collections::HashMap;
use std::sync::Mutex;

pub const ACCOUNT: &str = "home";
pub const URL: &str = "https://lists.example";
/// The time of the pretend host.
pub const NOW: u64 = 1_800_000_000_000;

/// The record of an account at `url`.
pub fn record(url: &str) -> AccountRecord {
    serde_json::from_value(json!({"name": "Home", "url": url})).expect("an account record")
}

pub fn account() -> AccountConfig {
    AccountConfig::from_record(ACCOUNT, &record(URL)).expect("an account")
}

/// An entry as KitchenOwl sends it, added by Ben on 2026-03-02.
pub fn item(id: u64, name: &str, description: &str, category: Option<(u64, u64, &str)>) -> Value {
    let mut item = json!({"id": id, "name": name, "description": description, "created_by": 2, "created_at": 1_772_409_600_000_u64, "icon": null});
    if let Some((id, ordering, name)) = category {
        item["category"] = json!({"id": id, "ordering": ordering, "name": name});
    }
    item
}

fn list(id: u64, name: &str, items: Vec<Value>, recent: Vec<Value>) -> Value {
    json!({"id": id, "name": name, "items": items, "recentItems": recent})
}

fn home(id: u64, name: &str) -> Value {
    let member: Vec<Value> = [(1, "Anna"), (2, "Ben"), (3, "Carl"), (4, "Dana")].iter().map(|(id, name)| json!({"id": id, "name": name, "username": name.to_lowercase()})).collect();
    json!({"id": id, "name": name, "member": member})
}

/// An answer to give instead of the data.
#[derive(Clone, Copy)]
pub enum Fault {
    Status(u16, &'static str),
    Body(&'static str),
    Host(&'static str),
    /// The server does the work, and its answer is lost.
    Lost(&'static str),
}

pub struct FakeKitchenOwl {
    pub version: u64,
    pub client: u64,
    pub households: Vec<Value>,
    /// The lists of a household, by its number.
    pub lists: Mutex<HashMap<u64, Value>>,
    /// The items of a household, by its number.
    pub items: Mutex<HashMap<u64, Vec<Value>>>,
    /// By the path below `/api/`, without its query.
    pub faults: HashMap<String, Fault>,
    /// The same, but only once something was written.
    pub faults_after_write: HashMap<String, Fault>,
    /// Writing requests answer "ok" and change nothing.
    pub ignores_writes: bool,
    pub log: Mutex<Vec<HttpRequest>>,
    /// The answers over 512 KiB, as the host keeps them (EXT-110).
    pub kept: Mutex<KeptAnswers>,
    /// The offsets asked for with `http/read`.
    pub reads: Mutex<Vec<u64>>,
    /// `http/read` fails from this offset on.
    pub chunks_end_at: Option<u64>,
}

fn answer(status: u16, body: &[u8]) -> HttpResponse {
    let body = base64::engine::general_purpose::STANDARD.encode(body);
    serde_json::from_value(json!({"status": status, "headers": [], "body_base64": body})).expect("an HTTP answer")
}

fn json_answer(value: &Value) -> HttpResponse {
    answer(200, value.to_string().as_bytes())
}

fn refusal(status: u16) -> HttpResponse {
    answer(status, br#"{"msg": "Refused"}"#)
}

/// An entry as an item of the household: without what belongs to the list.
fn as_item(row: &Value) -> Value {
    let mut item = row.clone();
    if let Some(fields) = item.as_object_mut() {
        fields.remove("description");
        fields.remove("created_by");
    }
    item
}

/// The items of every household, from what is on its lists and was bought.
fn catalog(lists: &HashMap<u64, Value>) -> HashMap<u64, Vec<Value>> {
    let rows = |list: &Value| ["items", "recentItems"].iter().flat_map(|key| list[*key].as_array().cloned().unwrap_or_default()).collect::<Vec<_>>();
    lists.iter().map(|(household, lists)| (*household, lists.as_array().into_iter().flatten().flat_map(rows).map(|r| as_item(&r)).collect())).collect()
}

/// The place of the entry of an item in the rows of a list.
fn place(list: &Value, key: &str, item: u64) -> Option<usize> {
    list[key].as_array()?.iter().position(|r| r["id"].as_u64() == Some(item))
}

fn take(list: &mut Value, key: &str, item: u64) -> Option<Value> {
    let at = place(list, key, item)?;
    list[key].as_array_mut().map(|rows| rows.remove(at))
}

fn put(list: &mut Value, item: &Value, description: &str) {
    take(list, "recentItems", item["id"].as_u64().unwrap_or_default());
    let mut row = item.clone();
    row["description"] = json!(description);
    row["created_by"] = json!(1);
    if let Some(rows) = list["items"].as_array_mut() {
        rows.push(row);
    }
}

/// Whether `body` is an object with no other field than the known ones.
fn only(body: &Value, known: &[&str]) -> bool {
    body.as_object().is_some_and(|fields| fields.keys().all(|k| known.contains(&k.as_str())))
}

impl FakeKitchenOwl {
    /// Two households with three lists.
    pub fn new() -> FakeKitchenOwl {
        let dairy = Some((5, 1, "🥛 Dairy"));
        let fruit = Some((6, 0, "🍎 Fruit"));
        let groceries = list(3, "Groceries", vec![item(10, "Milk", "2 l", dairy), item(11, "Apples", "6", fruit), item(12, "Salad", "a handful", None)], vec![item(13, "Bananas", "", fruit)]);
        let hardware = list(9, "Hardware store", vec![item(20, "Screws", "4 x 40 mm", None)], Vec::new());
        let seeds = list(11, "Seeds", vec![item(30, "Basil seeds", "", None)], Vec::new());
        FakeKitchenOwl {
            version: 128,
            client: 71,
            households: vec![home(7, "Home of Anna and Ben"), home(8, "Allotment")],
            items: Mutex::new(catalog(&HashMap::from([(7, json!([hardware.clone(), groceries.clone()])), (8, json!([seeds.clone()]))]))),
            lists: Mutex::new(HashMap::from([(7, json!([hardware, groceries])), (8, json!([seeds]))])),
            faults: HashMap::new(),
            faults_after_write: HashMap::new(),
            ignores_writes: false,
            log: Mutex::new(Vec::new()),
            kept: Mutex::new(KeptAnswers::default()),
            reads: Mutex::new(Vec::new()),
            chunks_end_at: None,
        }
    }

    /// The paths asked for, below `/api/`.
    pub fn asked(&self) -> Vec<String> {
        let prefix = format!("{URL}/api/");
        self.log.lock().unwrap().iter().map(|r| r.url.strip_prefix(&prefix).unwrap_or(&r.url).to_string()).collect()
    }

    /// The writing requests made.
    pub fn writes(&self) -> Vec<HttpRequest> {
        self.log.lock().unwrap().iter().filter(|r| r.method != "GET").cloned().collect()
    }

    /// The item of a household as the server holds it.
    pub fn held(&self, household: u64, item: u64) -> Option<Value> {
        self.items.lock().unwrap().get(&household)?.iter().find(|i| i["id"].as_u64() == Some(item)).cloned()
    }

    /// One of the three writing requests on the list `number`.
    fn write(&self, method: &str, number: u64, tail: &str, body: &Value) -> HttpResponse {
        let mut lists = self.lists.lock().unwrap();
        let Some((household, list)) = lists.iter_mut().find_map(|(h, l)| Some((*h, l.as_array_mut()?.iter_mut().find(|l| l["id"].as_u64() == Some(number))?))) else { return refusal(404) };
        let mut items = self.items.lock().unwrap();
        let items = items.entry(household).or_default();
        let by_id = |id: Option<u64>| items.iter().find(|i| i["id"].as_u64() == id).cloned();
        match (method, tail) {
            ("POST", "add-item-by-name") if only(body, &["name", "description"]) => {
                let Some(name) = body["name"].as_str().map(str::trim) else { return refusal(400) };
                let found = items.iter().find(|i| i["name"].as_str().is_some_and(|n| n.to_lowercase() == name.to_lowercase())).cloned();
                let item = found.unwrap_or_else(|| {
                    let new = json!({"id": 100 + items.len(), "name": name, "icon": null});
                    items.push(new.clone());
                    new
                });
                if place(list, "items", item["id"].as_u64().unwrap_or_default()).is_none() {
                    put(list, &item, body["description"].as_str().unwrap_or_default());
                }
                json_answer(&item)
            }
            ("PUT", _) if only(body, &["description"]) && body["description"].is_string() => {
                let Some(item) = by_id(tail.strip_prefix("item/").and_then(|i| i.parse().ok())) else { return refusal(404) };
                take(list, "items", item["id"].as_u64().unwrap_or_default());
                put(list, &item, body["description"].as_str().unwrap_or_default());
                json_answer(&item)
            }
            ("DELETE", "item") if only(body, &["item_id", "removed_at"]) => {
                if let Some(row) = take(list, "items", body["item_id"].as_u64().unwrap_or_default()) {
                    if let Some(recent) = list["recentItems"].as_array_mut() {
                        recent.insert(0, row);
                    }
                }
                json_answer(&json!({"msg": "DONE"}))
            }
            _ => refusal(400),
        }
    }

    fn answer_to(&self, request: &HttpRequest, path: &str) -> HttpResponse {
        if request.method == "GET" {
            return self.route(path);
        }
        if self.ignores_writes {
            return json_answer(&json!({"msg": "DONE"}));
        }
        let body = serde_json::from_str(request.body.as_deref().unwrap_or_default()).unwrap_or(Value::Null);
        let target = path.strip_prefix("shoppinglist/").and_then(|p| p.split_once('/')).and_then(|(n, tail)| Some((n.parse().ok()?, tail)));
        target.map_or_else(|| refusal(404), |(number, tail)| self.write(&request.method, number, tail, &body))
    }

    fn route(&self, path: &str) -> HttpResponse {
        if path == HEALTH {
            return json_answer(&json!({"msg": "OK", "version": self.version, "min_frontend_version": self.client}));
        }
        match path {
            "user" => json_answer(&json!({"id": 1, "name": "Anna", "username": "anna"})),
            "household" => json_answer(&Value::Array(self.households.clone())),
            _ => {
                let below = path.strip_prefix("household/").and_then(|p| p.split_once('/')).and_then(|(h, what)| Some((h.parse::<u64>().ok()?, what)));
                let found = match below {
                    Some((h, "shoppinglist")) => self.lists.lock().unwrap().get(&h).cloned(),
                    Some((h, "item")) => self.items.lock().unwrap().get(&h).map(|items| json!(items)),
                    _ => None,
                };
                found.map_or_else(|| answer(404, br#"{"msg": "Requested resource not found"}"#), |v| json_answer(&v))
            }
        }
    }
}

impl Net for FakeKitchenOwl {
    fn http(&self, request: &HttpRequest) -> Result<HttpResponse, RpcError> {
        let written = !self.writes().is_empty();
        self.log.lock().unwrap().push(request.clone());
        let prefix = format!("{URL}/api/");
        let below = request.url.strip_prefix(&prefix).unwrap_or_default();
        let path = below.split('?').next().unwrap_or_default();
        let fault = self.faults_after_write.get(path).filter(|_| written).or_else(|| self.faults.get(path));
        match fault {
            Some(Fault::Status(status, body)) => Ok(answer(*status, body.as_bytes())),
            Some(Fault::Body(body)) => Ok(answer(200, body.as_bytes())),
            Some(Fault::Host(words)) => Err(RpcError::new(INTERNAL_ERROR, words.to_string())),
            Some(Fault::Lost(words)) => {
                self.answer_to(request, path);
                Err(RpcError::new(INTERNAL_ERROR, words.to_string()))
            }
            None => Ok(self.kept.lock().unwrap().keep(self.answer_to(request, path))),
        }
    }

    fn read(&self, read: &HttpRead) -> Result<HttpChunk, RpcError> {
        self.reads.lock().unwrap().push(read.offset);
        if self.chunks_end_at.is_some_and(|end| read.offset >= end) {
            return Err(RpcError::new(INTERNAL_ERROR, "the answer is no longer kept"));
        }
        self.kept.lock().unwrap().read(read)
    }

    fn now_millis(&self) -> u64 {
        NOW
    }
}
