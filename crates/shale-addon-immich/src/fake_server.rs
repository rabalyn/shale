//! A pretend Immich for the tests, seen as the helper sees it: the host's `http/request`. It answers the two searches (both text fields
//! as substrings without case, `_` as any one character), one asset, its albums, the small pictures and the original (into "the spool"), the version and the
//! key's permissions, checks each permission as Immich does, can answer anything else instead, serves below a path and keeps every
//! request. An asset that is not there is answered with Immich's 400, not 404.

use crate::account::AccountConfig;
use crate::net::{Net, MAX_AT_ONCE};
use base64::Engine as _;
use serde_json::{json, Value};
use shale_source_protocol::framing::{RpcError, INTERNAL_ERROR};
use shale_source_protocol::{AccountRecord, HttpRequest, HttpResponse};
use std::collections::HashMap;
use std::sync::{Condvar, Mutex};
use std::time::Duration;

pub const ACCOUNT: &str = "home";
pub const URL: &str = "https://photos.example";

/// The id of the asset number `n`.
pub fn id(n: u32) -> String {
    format!("00000000-0000-4000-8000-{n:012}")
}

/// The record of an account at `url`, with these values of the form.
pub fn record(url: &str, values: Value) -> AccountRecord {
    let mut all = json!({"name": "Home", "url": url});
    for (k, v) in values.as_object().expect("an object") {
        all[k.as_str()] = v.clone();
    }
    serde_json::from_value(all).expect("an account record")
}

pub fn account(url: &str, values: Value) -> AccountConfig {
    AccountConfig::from_record(ACCOUNT, &record(url, values)).expect("an account")
}

/// An asset as Immich answers it; `kind` is IMAGE, VIDEO, AUDIO or OTHER.
pub fn asset(n: u32, name: &str, mime: &str, kind: &str) -> Value {
    // (the checksum is the base64 SHA-1 of "abc"; `libraryId` is null for a file that was uploaded)
    json!({"id": id(n), "checksum": "qZk+NkcGgWq6PiVxeFDCbJzQ2J0=", "libraryId": null, "type": kind, "originalFileName": name, "originalMimeType": mime, "localDateTime": "2026-05-04T14:03:00.000Z", "isTrashed": false,
        "width": 4032, "height": 3024, "tags": [], "people": [], "exifInfo": {"city": "Harbor", "description": ""}})
}

/// An answer to give instead of the data.
#[derive(Clone)]
pub enum Fault {
    Status(u16),
    Message(u16, &'static str),
    Body(&'static str),
    Host(&'static str),
}

/// Holds every request until [`MAX_AT_ONCE`] are inside, or the guard time is over (which only a broken build reaches).
#[derive(Default)]
struct Gate {
    inside: usize,
    most: usize,
    open: bool,
}

pub struct FakeImmich {
    pub base: String,
    pub permissions: Vec<&'static str>,
    /// Immich does not take the key: 401 to everything but the version.
    pub bad_key: bool,
    pub smart: bool,
    /// An asset may hold `"smart"`: the words the smart search finds it by.
    pub assets: Vec<Value>,
    /// The id of an asset and the name of an album that holds it.
    pub albums: Vec<(String, &'static str)>,
    /// By the path below `/api/`, for example `search/smart`.
    pub faults: HashMap<String, Fault>,
    /// The bytes of a small picture that is asked into the answer, not into the spool.
    pub small: Vec<u8>,
    pub log: Mutex<Vec<HttpRequest>>,
    pub hold: bool,
    gate: Mutex<Gate>,
    turned: Condvar,
}

fn answer(status: u16, body: &[u8]) -> HttpResponse {
    let body = base64::engine::general_purpose::STANDARD.encode(body);
    serde_json::from_value(json!({"status": status, "headers": [], "body_base64": body})).expect("an HTTP answer")
}

fn json_answer(value: &Value) -> HttpResponse {
    answer(200, value.to_string().as_bytes())
}

fn error(status: u16, message: &str) -> HttpResponse {
    answer(status, json!({"message": message, "error": "Error", "statusCode": status}).to_string().as_bytes())
}

/// The answer to a request into the spool: a blob for a 200, the status alone for an error, as the host does.
fn spooled(status: u16) -> HttpResponse {
    let mut answer = json!({"status": status, "headers": [], "body_base64": ""});
    if status == 200 {
        answer["blob"] = json!({"path": "b1", "size": 3, "sha256": "a".repeat(64)});
    }
    serde_json::from_value(answer).expect("an HTTP answer")
}

fn holds(value: &Value, wanted: &str) -> bool {
    let wanted: Vec<char> = wanted.to_lowercase().chars().collect();
    let fits = |part: &[char]| part.iter().zip(&wanted).all(|(c, w)| *w == '_' || c == w);
    value.as_str().is_some_and(|text| text.to_lowercase().chars().collect::<Vec<_>>().windows(wanted.len().max(1)).any(fits))
}

impl FakeImmich {
    pub fn new(base: &str) -> FakeImmich {
        FakeImmich {
            base: base.to_string(),
            permissions: vec!["asset.read", "asset.view", "asset.download", "album.read"],
            bad_key: false,
            smart: true,
            assets: Vec::new(),
            albums: Vec::new(),
            faults: HashMap::new(),
            small: b"a small picture".to_vec(),
            log: Mutex::new(Vec::new()),
            hold: false,
            gate: Mutex::new(Gate::default()),
            turned: Condvar::new(),
        }
    }

    pub fn most_at_once(&self) -> usize {
        self.gate.lock().unwrap().most
    }

    fn pass_gate(&self) {
        let mut gate = self.gate.lock().unwrap();
        gate.inside += 1;
        gate.most = gate.most.max(gate.inside);
        if gate.inside >= MAX_AT_ONCE {
            gate.open = true;
            self.turned.notify_all();
        }
        if self.hold {
            // a guard against a hang only: fewer than the limit inside would wait here
            let (held, _) = self.turned.wait_timeout_while(gate, Duration::from_secs(60), |g| !g.open).unwrap();
            gate = held;
        }
        gate.inside -= 1;
    }

    /// The paths below `/api/` asked, with their query, in the order they arrived.
    pub fn asked(&self) -> Vec<String> {
        let prefix = format!("{}/api/", self.base);
        self.log.lock().unwrap().iter().map(|r| r.url.strip_prefix(&prefix).unwrap_or(&r.url).to_string()).collect()
    }

    pub fn count(&self, path: &str) -> usize {
        self.asked().iter().filter(|a| a.as_str() == path).count()
    }

    fn need(&self, permission: &str) -> Option<HttpResponse> {
        let has = self.permissions.iter().any(|p| *p == permission || *p == "all");
        (!has).then(|| error(403, &format!("Missing required permission: {permission}")))
    }

    fn found(&self, asked: &str) -> Option<&Value> {
        self.assets.iter().find(|a| a["id"] == asked)
    }

    fn search(&self, smart: bool, question: &Value) -> HttpResponse {
        if let Some(refused) = self.need("asset.read") {
            return refused;
        }
        if smart && !self.smart {
            return error(400, "Smart search is not enabled");
        }
        let size = question["size"].as_u64().unwrap_or(250) as usize;
        let hit = |a: &&Value| {
            if let Some(name) = question["originalFileName"].as_str() {
                holds(&a["originalFileName"], name)
            } else if let Some(text) = question["description"].as_str() {
                holds(&a["exifInfo"]["description"], text)
            } else {
                question["query"].as_str().is_some_and(|q| holds(&a["smart"], q))
            }
        };
        let page = question["page"].as_u64().unwrap_or(1) as usize;
        let mut found = self.assets.iter().filter(|a| a["isTrashed"] != true).filter(hit).skip(size * (page - 1));
        let items: Vec<&Value> = found.by_ref().take(size).collect();
        // (Immich names the next page as a string)
        let next = found.next().map(|_| (page + 1).to_string());
        json_answer(&json!({"albums": {"items": []}, "assets": {"items": items, "nextPage": next}}))
    }

    fn picture(&self, asked: &str, what: &str, to_blob: bool) -> HttpResponse {
        let permission = if what == "original" { "asset.download" } else { "asset.view" };
        if let Some(refused) = self.need(permission) {
            return if to_blob { spooled(403) } else { refused };
        }
        match (self.found(asked).is_some(), to_blob) {
            (true, true) => spooled(200),
            (true, false) => answer(200, &self.small),
            (false, true) => spooled(400),
            (false, false) => error(400, "Not found or no asset.view access"),
        }
    }

    fn get(&self, path: &str, query: &str, to_blob: bool) -> HttpResponse {
        if path == "server/version" {
            return json_answer(&json!({"major": 2, "minor": 5, "patch": 1}));
        }
        if path == "api-keys/me" {
            return json_answer(&json!({"id": "k", "permissions": self.permissions}));
        }
        if path == "albums" {
            let asked = query.strip_prefix("assetId=").unwrap_or_default();
            let found: Vec<Value> = self.albums.iter().filter(|a| a.0 == asked).map(|a| json!({"albumName": a.1})).collect();
            return self.need("album.read").unwrap_or_else(|| json_answer(&Value::Array(found)));
        }
        let Some(rest) = path.strip_prefix("assets/") else {
            return error(404, "Cannot GET");
        };
        match rest.split_once('/') {
            Some((asked, what)) => self.picture(asked, what, to_blob),
            None => self.need("asset.read").unwrap_or_else(|| self.found(rest).map_or_else(|| error(400, "Not found or no asset.read access"), json_answer)),
        }
    }
}

impl Net for FakeImmich {
    fn http(&self, request: &HttpRequest) -> Result<HttpResponse, RpcError> {
        self.log.lock().unwrap().push(request.clone());
        self.pass_gate();
        let Some(rest) = request.url.strip_prefix(&format!("{}/api/", self.base)) else {
            return Ok(answer(404, b"<html>not here</html>"));
        };
        let (path, query) = rest.split_once('?').unwrap_or((rest, ""));
        match self.faults.get(path) {
            Some(Fault::Status(status)) if request.to_blob => return Ok(spooled(*status)),
            Some(Fault::Status(status)) => return Ok(error(*status, "no")),
            Some(Fault::Message(status, message)) => return Ok(error(*status, message)),
            Some(Fault::Body(body)) => return Ok(answer(200, body.as_bytes())),
            Some(Fault::Host(words)) => return Err(RpcError::new(INTERNAL_ERROR, *words)),
            None => {}
        }
        if self.bad_key && path != "server/version" {
            return Ok(if request.to_blob { spooled(401) } else { error(401, "Invalid API key") });
        }
        let question: Value = request.body.as_deref().and_then(|b| serde_json::from_str(b).ok()).unwrap_or_default();
        Ok(match (request.method.as_str(), path) {
            ("POST", "search/metadata") => self.search(false, &question),
            ("POST", "search/smart") => self.search(true, &question),
            ("GET", _) => self.get(path, query, request.to_blob),
            _ => error(400, "not a read"),
        })
    }
}

/// An Immich with one picture of everything that a card shows, and its coordinates.
pub fn filled(base: &str) -> FakeImmich {
    let mut f = FakeImmich::new(base);
    let mut beach = asset(1, "beach.heic", "image/heic", "IMAGE");
    beach["exifInfo"] = json!({"make": "Acme", "model": "Phone 9", "lensModel": "Wide 24", "fNumber": 2.8, "exposureTime": "1/250", "iso": 100, "focalLength": 35.0,
        "city": "Harbor", "state": "North", "country": "Norland", "description": "Evening at the beach", "fileSizeInByte": 3_400_000, "latitude": 53.123456, "longitude": 9.654321});
    beach["tags"] = json!([{"value": "Trips/Sea", "name": "Sea"}]);
    beach["people"] = json!([{"name": "Ada", "isHidden": false}, {"name": "Hidden Person", "isHidden": true}, {"name": "", "isHidden": false}, {"name": null}]);
    beach["smart"] = json!("sand water beach");
    f.assets.push(beach);
    f.albums.push((id(1), "Summer"));
    f
}
