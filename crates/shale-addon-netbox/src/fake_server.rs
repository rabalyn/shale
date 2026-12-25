//! A pretend NetBox for the tests, seen as the helper sees it: the host's `http/request`. It answers lists (`?q=`, `limit`,
//! `fields=`, `site_id=`; `q` is looked for in an object's own texts, not in the names of what it points to, as NetBox does),
//! single objects and `status/`, filters by custom fields as 4.7 was measured to (a filter it does not know is ignored), has their
//! definitions and choice sets, can refuse types and paths, serves below a path, speaks as a version before 4.1 (no `display_url`),
//! and keeps every request. The login the host would add is made from the manifest, so both kinds of token are seen as the host sends them.

use crate::account::AccountConfig;
use crate::kinds::KINDS;
use crate::net::{Net, MAX_AT_ONCE};
use base64::Engine as _;
use serde_json::{json, Value};
use shale_source_protocol::framing::{RpcError, INTERNAL_ERROR};
use shale_source_protocol::{AccountRecord, HttpRequest, HttpResponse, Manifest};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Condvar, Mutex};
use std::time::Duration;

pub const ACCOUNT: &str = "home";
pub const URL: &str = "https://netbox.example";

/// The header the host adds for this token, by the manifest's credential declaration (EXT-443).
pub fn login(token: &str) -> String {
    let manifest: Manifest = toml::from_str(crate::MANIFEST).expect("manifest.toml is a manifest");
    let credential = manifest.credential.expect("the manifest declares a credential");
    match credential.bearer_prefix {
        Some(prefix) if token.starts_with(&prefix) => format!("Bearer {token}"),
        _ => format!("Token {token}"),
    }
}

/// The record of an account at `url`, with these values of the form.
pub fn record(url: &str, values: Value) -> AccountRecord {
    let mut all = json!({"name": "Home", "url": url});
    for (k, v) in values.as_object().expect("an object") {
        all[k.as_str()] = v.clone();
    }
    serde_json::from_value(all).expect("an account record")
}

/// Every type chosen.
pub fn all_types() -> Value {
    Value::Object(KINDS.iter().map(|k| (k.setting.to_string(), Value::Bool(true))).collect())
}

pub fn account(url: &str, values: Value) -> AccountConfig {
    AccountConfig::from_record(ACCOUNT, &record(url, values)).expect("an account")
}

/// An answer to give instead of the data.
#[derive(Clone)]
pub enum Fault {
    Status(u16),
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

pub struct FakeNetbox {
    pub base: String,
    pub version: &'static str,
    /// The token the host would send; its login is in `logins`.
    pub token: &'static str,
    /// NetBox does not take the token (wrong, expired, disabled): 403 to everything, `status/` too.
    pub bad_token: bool,
    objects: HashMap<String, Vec<Value>>,
    /// By the path below `/api/`, for example `dcim/devices/`.
    pub faults: HashMap<&'static str, Fault>,
    /// For the look-up of sites alone (`dcim/sites/…&fields=id,name`, NBX-017): of this word, or of every word when it is empty.
    pub lookup_fault: Mutex<Option<(&'static str, Fault)>>,
    /// Takes `site_id` like a filter it does not know: every site.
    pub ignores_site_id: bool,
    /// Takes every filter of a custom field like one it does not know.
    pub ignores_fields: AtomicBool,
    pub log: Mutex<Vec<HttpRequest>>,
    pub logins: Mutex<Vec<String>>,
    pub hold: bool,
    gate: Mutex<Gate>,
    turned: Condvar,
}

fn answer(status: u16, body: &[u8]) -> HttpResponse {
    let body = base64::engine::general_purpose::STANDARD.encode(body);
    serde_json::from_value(json!({"status": status, "headers": [], "body_base64": body})).expect("an HTTP answer")
}

fn decoded(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let escaped = (bytes[i] == b'%').then(|| text.get(i + 1..i + 3)).flatten().and_then(|h| u8::from_str_radix(h, 16).ok());
        out.push(escaped.unwrap_or(bytes[i]));
        i += if escaped.is_some() { 3 } else { 1 };
    }
    String::from_utf8_lossy(&out).into_owned()
}

impl FakeNetbox {
    pub fn new(base: &str) -> FakeNetbox {
        FakeNetbox {
            base: base.to_string(),
            version: "4.5.2",
            token: "nbt_key.secret",
            bad_token: false,
            objects: HashMap::new(),
            faults: HashMap::new(),
            lookup_fault: Mutex::new(None),
            ignores_site_id: false,
            ignores_fields: AtomicBool::new(false),
            log: Mutex::new(Vec::new()),
            logins: Mutex::new(Vec::new()),
            hold: false,
            gate: Mutex::new(Gate::default()),
            turned: Condvar::new(),
        }
    }

    pub fn put(&mut self, path: &str, object: Value) {
        self.objects.entry(path.to_string()).or_default().push(object);
    }

    /// A custom field: its name, type, filter logic and the object types that have it.
    pub fn define(&mut self, name: &str, kind: &str, logic: &str, models: &[&str]) {
        self.define_with(name, kind, logic, models, json!({}));
    }

    /// The same, with more of the definition: a choice set or the related type. A field defined again replaces the one before.
    pub fn define_with(&mut self, name: &str, kind: &str, logic: &str, models: &[&str], more: Value) {
        let mut field = json!({"name": name, "label": "", "type": {"value": kind}, "filter_logic": {"value": logic}, "object_types": models});
        for (key, value) in more.as_object().expect("an object") {
            field[key.as_str()] = value.clone();
        }
        let all = self.objects.entry("extras/custom-fields".to_string()).or_default();
        all.retain(|f| f["name"] != name);
        all.push(field);
    }

    /// Whether the object passes the custom field filters of a query, as NetBox 4.7 was measured to filter; an error where NetBox
    /// answers 400. Several values of one filter are one of them.
    fn passes(&self, path: &str, query: &str, object: &Value) -> Result<bool, ()> {
        let model = KINDS.iter().find(|k| k.path == path).map_or("", |k| k.model);
        let mut wanted: HashMap<(String, bool), Vec<String>> = HashMap::new();
        for (key, value) in query.split('&').filter_map(|p| p.strip_prefix("cf_")?.split_once('=')) {
            let (name, contains) = key.strip_suffix("__ic").map_or((key, false), |name| (name, true));
            wanted.entry((name.to_string(), contains)).or_default().push(decoded(value).to_lowercase());
        }
        let defined = self.objects.get("extras/custom-fields").map(Vec::as_slice).unwrap_or_default();
        let mut all = true;
        for ((name, contains), values) in wanted {
            let of_model = |f: &&Value| f["name"] == *name && f["object_types"].as_array().is_some_and(|t| t.iter().any(|t| t == model));
            let Some(field) = defined.iter().find(of_model) else { continue };
            let (kind, logic) = (field["type"]["value"].as_str().unwrap_or_default(), field["filter_logic"]["value"].as_str().unwrap_or_default());
            if logic == "disabled" || self.ignores_fields.load(Ordering::SeqCst) {
                continue;
            }
            let stored = &object["custom_fields"][&name];
            let texts: Vec<String> = stored.as_array().map_or_else(|| vec![stored], |a| a.iter().collect()).iter().filter_map(|v| v["value"].as_str().or_else(|| v.as_str()).map(str::to_lowercase)).collect();
            let holds = |part: bool| values.iter().any(|w| texts.iter().any(|t| if part { t.contains(w) } else { t == w }));
            let numbers = |of: &dyn Fn(&Value) -> Option<i64>| -> Result<bool, ()> {
                let asked: Vec<i64> = values.iter().map(|v| v.parse().map_err(|_| ())).collect::<Result<_, _>>()?;
                let items = stored.as_array().map_or_else(|| vec![stored], |a| a.iter().collect());
                Ok(items.into_iter().filter_map(of).any(|n| asked.contains(&n)))
            };
            all &= match (kind, contains) {
                ("text" | "url", false) => holds(logic == "loose"),
                ("text" | "url", true) if logic == "exact" => holds(true),
                ("select" | "multiselect", contains) => holds(contains),
                ("object" | "multiobject", false) => numbers(&|v| v["id"].as_i64())?,
                ("integer", false) => numbers(&Value::as_i64)?,
                _ => continue,
            };
        }
        Ok(all)
    }

    /// The addresses asked, in the order they arrived.
    pub fn urls(&self) -> Vec<String> {
        self.log.lock().unwrap().iter().map(|r| r.url.clone()).collect()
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

    /// An object as this version answers it: `display_url` since 4.1, only the fields asked for.
    fn shown(&self, path: &str, object: &Value, fields: Option<&str>) -> Value {
        let mut out = object.clone();
        let old = self.version.starts_with("3.") || self.version.starts_with("4.0");
        if let Some(map) = out.as_object_mut() {
            let id = map.get("id").and_then(Value::as_u64).unwrap_or(0);
            if !old {
                map.entry("display_url").or_insert_with(|| json!(format!("{}/{path}/{id}/", self.base)));
            }
            if let Some(fields) = fields {
                map.retain(|k, _| fields.split(',').any(|f| f == k));
            }
        }
        out
    }

    /// The `site_id`s of a query, where the list knows the filter (NetBox ignores one that it does not know).
    fn sites_asked(&self, path: &str, query: &str) -> Vec<u64> {
        let knows = !self.ignores_site_id && KINDS.iter().any(|k| k.path == path && k.in_site);
        let asked = query.split('&').filter_map(|p| p.strip_prefix("site_id=")).filter_map(|id| id.parse().ok());
        if knows {
            asked.collect()
        } else {
            Vec::new()
        }
    }

    fn data(&self, tail: &str, query: &str) -> HttpResponse {
        let param = |name: &str| query.split('&').filter_map(|p| p.split_once('=')).find(|p| p.0 == name).map(|p| p.1);
        if tail == "status/" {
            return answer(200, json!({"netbox-version": self.version}).to_string().as_bytes());
        }
        let tail = tail.trim_end_matches('/');
        let (path, id) = match tail.rsplit_once('/').and_then(|(p, i)| Some((p, i.parse::<u64>().ok()?))) {
            Some((path, id)) => (path, Some(id)),
            None => (tail, None),
        };
        let all = self.objects.get(path).map(Vec::as_slice).unwrap_or_default();
        let body = match id {
            Some(id) => match all.iter().find(|o| o["id"] == id) {
                Some(object) => self.shown(path, object, param("fields")),
                None => return answer(404, br#"{"detail":"Not found."}"#),
            },
            None => {
                let q = param("q").map(decoded).unwrap_or_default().to_lowercase();
                let limit = param("limit").and_then(|l| l.parse().ok()).unwrap_or(50);
                let offset = param("offset").and_then(|o| o.parse().ok()).unwrap_or(0);
                let sites = self.sites_asked(path, query);
                let known = self.objects.get("dcim/sites").map(Vec::as_slice).unwrap_or_default();
                if sites.iter().any(|id| !known.iter().any(|s| s["id"] == *id)) {
                    return answer(400, br#"{"site_id":["Select a valid choice."]}"#);
                }
                let own = |o: &Value| q.is_empty() || o.as_object().is_some_and(|map| map.iter().filter(|(k, _)| *k != "last_updated").filter_map(|(_, v)| v.as_str()).any(|t| t.to_lowercase().contains(&q)));
                let there = |o: &&Value| {
                    let site = if o["scope_type"] == "dcim.site" { &o["scope"] } else { &o["site"] };
                    sites.is_empty() || site["id"].as_u64().is_some_and(|id| sites.contains(&id))
                };
                // (the lists of definitions and choice sets take a name or a number)
                let named: Vec<&str> = query.split('&').filter_map(|p| p.strip_prefix("name=")).collect();
                let meant = |o: &&Value| {
                    let by_name = path != "extras/custom-fields" || named.is_empty() || named.iter().any(|n| o["name"] == *n);
                    by_name && (path != "extras/custom-field-choice-sets" || param("id").is_none_or(|id| o["id"].as_u64() == id.parse().ok()))
                };
                let mut matched: Vec<&Value> = Vec::new();
                for object in all.iter().filter(|o| own(o)).filter(there).filter(meant) {
                    match self.passes(path, query, object) {
                        Ok(true) => matched.push(object),
                        Ok(false) => {}
                        Err(()) => return answer(400, br#"{"cf":["Enter a whole number."]}"#),
                    }
                }
                let count = matched.len();
                let found: Vec<Value> = matched.into_iter().skip(offset).take(limit).map(|o| self.shown(path, o, param("fields"))).collect();
                let next = (offset + found.len() < count).then(|| format!("{}/api/{path}/?offset={}", self.base, offset + found.len()));
                json!({"count": count, "next": next, "previous": null, "results": found})
            }
        };
        answer(200, body.to_string().as_bytes())
    }
}

impl Net for FakeNetbox {
    fn http(&self, request: &HttpRequest) -> Result<HttpResponse, RpcError> {
        self.log.lock().unwrap().push(request.clone());
        self.logins.lock().unwrap().push(login(self.token));
        let Some(rest) = request.url.strip_prefix(&format!("{}/api/", self.base)) else {
            return Ok(answer(404, b"<html>not here</html>"));
        };
        let (tail, query) = rest.split_once('?').unwrap_or((rest, ""));
        let lookup = tail == "dcim/sites/" && query.ends_with("&fields=id,name");
        // (the look-ups of sites are at most three, so they are not held for a fourth)
        if !lookup {
            self.pass_gate();
        }
        if self.bad_token {
            return Ok(answer(403, br#"{"detail":"Invalid v2 token"}"#));
        }
        let fails = |word: &str| lookup && (word.is_empty() || query.starts_with(&format!("q={word}&")));
        let of_lookup = self.lookup_fault.lock().unwrap().clone().filter(|(word, _)| fails(word)).map(|(_, fault)| fault);
        Ok(match of_lookup.as_ref().or_else(|| self.faults.get(tail)) {
            Some(Fault::Status(status)) => answer(*status, br#"{"detail":"no"}"#),
            Some(Fault::Body(body)) => answer(200, body.as_bytes()),
            Some(Fault::Host(words)) => return Err(RpcError::new(INTERNAL_ERROR, *words)),
            None => self.data(tail, query),
        })
    }
}

/// A NetBox with one object of each type whose name holds "core".
pub fn filled(base: &str) -> FakeNetbox {
    let mut f = FakeNetbox::new(base);
    let named = |id: u64, name: &str| json!({"id": id, "display": name, "name": name, "status": {"value": "active", "label": "Active"}, "site": {"name": "Berlin"}, "description": "The core of it", "tags": [{"name": "prod"}], "last_updated": "2026-12-14T10:00:00Z"});
    f.put("dcim/devices", json!({"id": 1, "display": "core-sw1", "name": "core-sw1", "status": {"label": "Active"}, "role": {"name": "Switch"}, "device_type": {"model": "X440", "manufacturer": {"name": "Acme"}}, "site": {"name": "Berlin"}, "location": {"name": "Room 1"}, "rack": {"name": "R1"}, "position": 12.0, "platform": {"name": "EOS"}, "serial": "SN1", "asset_tag": "A-1", "primary_ip4": {"address": "10.0.0.1/24"}, "primary_ip6": null, "cluster": null, "tenant": {"name": "Ops"}, "description": "Core switch", "comments": "secret note", "custom_fields": {"x": 1}, "tags": [{"name": "prod"}], "last_updated": "2026-12-14T10:00:00Z"}));
    let mut vm = named(2, "core-vm");
    vm["vcpus"] = json!(4.0);
    vm["memory"] = json!(8192);
    vm["disk"] = json!(100);
    vm["cluster"] = json!({"name": "c1"});
    f.put("virtualization/virtual-machines", vm);
    f.put("ipam/ip-addresses", json!({"id": 3, "display": "10.9.0.1/24", "address": "10.9.0.1/24", "status": {"label": "Active"}, "dns_name": "core.example", "vrf": {"name": "blue"}, "assigned_object_type": "dcim.interface", "assigned_object": {"name": "eth0", "device": {"name": "core-sw1"}}, "description": "core uplink"}));
    f.put("ipam/prefixes", json!({"id": 4, "display": "10.9.0.0/24", "prefix": "10.9.0.0/24", "status": {"label": "Active"}, "scope_type": "dcim.site", "scope": {"name": "Berlin"}, "vlan": {"display": "core (100)", "name": "core"}, "description": "core net"}));
    let mut vlan = named(5, "core-vlan");
    vlan["vid"] = json!(100);
    f.put("ipam/vlans", vlan);
    f.put("dcim/sites", named(6, "core-site"));
    f.put("dcim/racks", named(8, "core-rack"));
    let mut room = named(7, "core-room");
    room["parent"] = json!({"name": "core-floor"});
    room["facility"] = json!("F-1");
    room["tenant"] = json!({"name": "Ops"});
    room["rack_count"] = json!(2);
    room["device_count"] = json!(0);
    f.put("dcim/locations", room);
    f.put("circuits/circuits", json!({"id": 9, "display": "core-circuit", "cid": "core-circuit", "status": {"label": "Active"}, "type": {"name": "Fibre"}, "provider": {"name": "ISP"}}));
    f.put("virtualization/clusters", named(10, "core-cluster"));
    f.put("tenancy/tenants", named(11, "core-tenant"));
    f
}
