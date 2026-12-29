//! A pretend forge that takes writes (FRG-180, FRG-186, FRG-188, FRG-189, DEV-130): one in-process server that speaks the REST routes the helper's writes and lookups use, in the
//! shape of GitHub, of Gitea and Forgejo, or of GitLab, keeps what was written (issues, merge requests, comments, labels, reactions) and **records every request with its
//! method, its path and query, and its body**, so a test lists exactly what the helper sent. It can be made to misbehave on the next write: an error status that stores nothing,
//! a network error that stores nothing, an answer that is lost after the write was stored, a 5xx after it was stored, an answer that cannot be read after it was stored.
//!
//! **The bodies of this fake are written by hand** from the documentation of the three REST APIs, not recorded from a real forge (the reads of the other fakes are recorded):
//! the reads and writes of the real forges are tried by the opt-in live test of #1338. It also follows the habits of the forges the helper must not trust: GitHub and GitLab
//! create a label that an issue names and does not exist (the helper must check the labels first, and a test sees `labels()` grow if it does not), a forge caps the page size
//! (`set_page_cap`), and Gitea does not take a draft pull request.

use crate::net::Net;
use base64::Engine as _;
use serde_json::{json, Value};
use shale_source_protocol::framing::{RpcError, INTERNAL_ERROR};
use shale_source_protocol::{Header, HttpRequest, HttpResponse};
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

/// The login of the account the token belongs to.
pub const OWN: &str = "me";
/// Another person of the forge.
pub const OTHER: &str = "someone";
/// The repository the fake serves (the path of the project on GitLab).
pub const REPO: &str = "labowner/forge-lab";
/// A time before every lookup of the tests.
pub const EARLY: &str = "2026-12-16T08:00:00Z";
/// The time the fake gives what is written now.
pub const NOW: &str = "2026-12-16T10:00:00Z";

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Which forge the fake is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flavour {
    Github,
    Gitea,
    Gitlab,
}

impl Flavour {
    /// The address of the API, as the account's `api` names it.
    fn api(self) -> &'static str {
        match self {
            Flavour::Github => "https://api.github.com",
            Flavour::Gitea => "https://forge.example/api/v1",
            Flavour::Gitlab => "https://gitlab.example/api/v4",
        }
    }

    /// The address of the forge's web site and the kind the account names, for the record of the account.
    pub fn site(self) -> (&'static str, &'static str) {
        match self {
            Flavour::Github => ("https://github.com", "github"),
            Flavour::Gitea => ("https://forge.example", "gitea"),
            Flavour::Gitlab => ("https://gitlab.example", "gitlab"),
        }
    }
}

/// What the fake does to the next write request (one that is not a `GET`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fault {
    /// This status with `{"message": "..."}`; nothing is stored.
    Status(u16),
    /// The request fails with this error of the host; nothing is stored.
    Network(&'static str),
    /// The write is stored and then the answer is lost: the request fails with this error of the host.
    LostAnswer(&'static str),
    /// The write is stored and the answer is this status.
    StoredThen(u16),
    /// The write is stored and the answer is `201` with a body that is no JSON.
    Garbled,
}

/// A request as the fake saw it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Logged {
    pub method: String,
    /// The path and the query below the API.
    pub target: String,
    pub body: String,
    pub follow: bool,
    /// The names of the headers, in lower case.
    pub headers: Vec<String>,
}

impl Logged {
    /// `METHOD target`, for lists of the requests a test compares.
    pub fn line(&self) -> String {
        format!("{} {}", self.method, self.target)
    }
}

struct Pull {
    head: String,
    base: String,
    draft: bool,
}

struct Item {
    number: u64,
    title: String,
    body: String,
    open: bool,
    labels: Vec<String>,
    pull: Option<Pull>,
    author: String,
    created: String,
}

struct Note {
    id: u64,
    number: u64,
    body: String,
    author: String,
    created: String,
}

struct Reaction {
    id: u64,
    number: u64,
    note: Option<u64>,
    content: String,
    user: String,
}

struct State {
    log: Vec<Logged>,
    items: Vec<Item>,
    notes: Vec<Note>,
    reactions: Vec<Reaction>,
    labels: Vec<(u64, String)>,
    /// The labels of the organisation that owns `REPO` (Gitea and Forgejo); `None`: the owner is a person and the forge has no such organisation (404).
    org_labels: Option<Vec<(u64, String)>>,
    /// The status that the list of the organisation's labels answers instead of the list.
    org_fault: Option<u16>,
    next: u64,
    now: String,
    fault: Option<Fault>,
    /// `(reads that still work, status)`: every read after them answers this status.
    read_fault: Option<(usize, u16)>,
    reads: usize,
    cap: Option<usize>,
    waits: Vec<Duration>,
}

pub struct WriteFake {
    flavour: Flavour,
    state: Mutex<State>,
}

type Answer = (u16, Value, Vec<Header>);

fn query_of(query: &str, name: &str) -> Option<String> {
    query.split('&').find_map(|pair| pair.split_once('=').filter(|(k, _)| *k == name).map(|(_, v)| v.to_string()))
}

/// The text of a query value, `%XX` undone (the helper encodes everything but the unreserved characters).
fn decoded(text: &str) -> String {
    let b = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            if let Some(byte) = text.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok()) {
                out.push(byte);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn text_of(v: &Value, key: &str) -> String {
    v.get(key).and_then(Value::as_str).unwrap_or("").to_string()
}

fn number_of(s: &str) -> Option<u64> {
    s.parse().ok()
}

impl WriteFake {
    pub fn new(flavour: Flavour) -> std::sync::Arc<WriteFake> {
        let labels = vec![(1, "bug".to_string()), (2, "docs".to_string()), (3, "ready".to_string())];
        let state = State { log: vec![], items: vec![], notes: vec![], reactions: vec![], labels, org_labels: None, org_fault: None, next: 100, now: NOW.into(), fault: None, read_fault: None, reads: 0, cap: None, waits: vec![] };
        std::sync::Arc::new(WriteFake { flavour, state: Mutex::new(state) })
    }

    /// The next write request misbehaves like this.
    pub fn fail_next_write(&self, fault: Fault) {
        lock(&self.state).fault = Some(fault);
    }

    /// After `working` more reads (`GET`), every read answers this status.
    pub fn fail_reads_after(&self, working: usize, status: u16) {
        let mut s = lock(&self.state);
        let reads = s.reads;
        s.read_fault = Some((reads + working, status));
    }

    /// The most items a page holds, whatever the request asks for.
    pub fn set_page_cap(&self, cap: usize) {
        lock(&self.state).cap = Some(cap);
    }

    /// Every request, in order.
    pub fn log(&self) -> Vec<Logged> {
        lock(&self.state).log.clone()
    }

    /// The requests that are not a `GET`.
    pub fn writes(&self) -> Vec<Logged> {
        self.log().into_iter().filter(|r| r.method != "GET").collect()
    }

    pub fn count(&self) -> usize {
        lock(&self.state).log.len()
    }

    pub fn waits(&self) -> Vec<Duration> {
        lock(&self.state).waits.clone()
    }

    /// The owner of `REPO` becomes an organisation (Gitea and Forgejo) that has these labels; their ids are not the repository's, even for a name the repository has too.
    pub fn set_org_labels(&self, names: &[&str]) {
        let mut s = lock(&self.state);
        let mut list = Vec::new();
        for name in names {
            list.push((s.next, (*name).to_string()));
            s.next += 1;
        }
        s.org_labels = Some(list);
    }

    /// The ids and names of the organisation's labels (empty for a person).
    pub fn org_label_ids(&self) -> Vec<(u64, String)> {
        lock(&self.state).org_labels.clone().unwrap_or_default()
    }

    /// The ids and names of the repository's labels.
    pub fn repo_label_ids(&self) -> Vec<(u64, String)> {
        lock(&self.state).labels.clone()
    }

    /// Only the list of the organisation's labels answers this status; every other request works.
    pub fn fail_org_labels(&self, status: u16) {
        lock(&self.state).org_fault = Some(status);
    }

    /// The names of the labels the forge has.
    pub fn labels(&self) -> Vec<String> {
        lock(&self.state).labels.iter().map(|(_, n)| n.clone()).collect()
    }

    /// How many issues and merge requests the forge holds.
    pub fn item_count(&self) -> usize {
        lock(&self.state).items.len()
    }

    /// How many comments the forge holds.
    pub fn note_count(&self) -> usize {
        lock(&self.state).notes.len()
    }

    /// The title, body and labels of an issue as the forge stores them.
    pub fn stored(&self, number: u64) -> Option<(String, String, Vec<String>, bool)> {
        lock(&self.state).items.iter().find(|i| i.number == number).map(|i| (i.title.clone(), i.body.clone(), i.labels.clone(), i.open))
    }

    /// The text of the comments of an item, oldest first.
    pub fn note_bodies(&self, number: u64) -> Vec<String> {
        lock(&self.state).notes.iter().filter(|n| n.number == number).map(|n| n.body.clone()).collect()
    }

    /// An issue that is there already: its number.
    pub fn seed_issue(&self, title: &str, body: &str, author: &str, created: &str) -> u64 {
        let mut s = lock(&self.state);
        let number = s.items.iter().map(|i| i.number).max().unwrap_or(0) + 1;
        s.items.push(Item { number, title: title.into(), body: body.into(), open: true, labels: vec![], pull: None, author: author.into(), created: created.into() });
        number
    }

    /// A pull request (merge request) that is there already: its number.
    pub fn seed_pull(&self, head: &str, base: &str, title: &str, author: &str, created: &str) -> u64 {
        let number = self.seed_issue(title, "", author, created);
        if let Some(item) = lock(&self.state).items.iter_mut().find(|i| i.number == number) {
            item.pull = Some(Pull { head: head.into(), base: base.into(), draft: false });
        }
        number
    }

    /// A comment that is there already.
    pub fn seed_note(&self, number: u64, body: &str, author: &str, created: &str) {
        let mut s = lock(&self.state);
        let id = s.next;
        s.next += 1;
        s.notes.push(Note { id, number, body: body.into(), author: author.into(), created: created.into() });
    }

    /// A reaction that is there already.
    pub fn seed_reaction(&self, number: u64, content: &str, user: &str) {
        let mut s = lock(&self.state);
        let id = s.next;
        s.next += 1;
        s.reactions.push(Reaction { id, number, note: None, content: content.into(), user: user.into() });
    }
}

impl State {
    fn now_item(&mut self, title: &str, body: &str, labels: Vec<String>, pull: Option<Pull>) -> u64 {
        let number = self.items.iter().map(|i| i.number).max().unwrap_or(0) + 1;
        self.items.push(Item { number, title: title.into(), body: body.into(), open: true, labels, pull, author: OWN.into(), created: self.now.clone() });
        number
    }

    /// The names a request names its labels by: names (GitHub, GitLab), or ids (Gitea). A label the forge does not have is **created** by GitHub and GitLab, like they do.
    fn label_names(&mut self, wanted: &Value) -> Vec<String> {
        let mut out = Vec::new();
        let list: Vec<Value> = match wanted {
            Value::Array(a) => a.clone(),
            Value::String(s) => s.split(',').filter(|n| !n.is_empty()).map(|n| Value::String(n.to_string())).collect(),
            _ => vec![],
        };
        for entry in list {
            let name = match &entry {
                Value::Number(id) => {
                    // an id of the repository or of its organisation; one that is neither is dropped without a word, like Gitea does, and none creates a label
                    let own = self.labels.iter().chain(self.org_labels.iter().flatten()).find(|(i, _)| Some(*i) == id.as_u64());
                    out.extend(own.map(|(_, n)| n.clone()));
                    continue;
                }
                Value::String(n) => n.clone(),
                _ => continue,
            };
            if !self.labels.iter().any(|(_, n)| *n == name) {
                let id = self.next;
                self.next += 1;
                self.labels.push((id, name.clone()));
            }
            out.push(name);
        }
        out
    }

    fn label_json(&self, name: &str) -> Value {
        let id = self.labels.iter().chain(self.org_labels.iter().flatten()).find(|(_, n)| n == name).map_or(0, |(i, _)| *i);
        json!({"id": id, "name": name, "color": "ededed"})
    }

    fn item_json(&self, flavour: Flavour, it: &Item, pulls_endpoint: bool) -> Value {
        let comments = self.notes.iter().filter(|n| n.number == it.number).count();
        if flavour == Flavour::Gitlab {
            let mut v = json!({"iid": it.number, "title": it.title, "description": it.body, "state": if it.open { "opened" } else { "closed" }, "labels": it.labels, "author": {"username": it.author},
                "created_at": it.created, "updated_at": it.created, "web_url": format!("https://gitlab.example/{REPO}/-/issues/{}", it.number), "user_notes_count": comments});
            if let Some(p) = &it.pull {
                v["source_branch"] = json!(p.head);
                v["target_branch"] = json!(p.base);
                v["draft"] = json!(p.draft);
            }
            return v;
        }
        let labels: Vec<Value> = it.labels.iter().map(|n| self.label_json(n)).collect();
        let mut v = json!({"number": it.number, "title": it.title, "body": it.body, "state": if it.open { "open" } else { "closed" }, "labels": labels, "user": {"login": it.author},
            "created_at": it.created, "updated_at": it.created, "comments": comments, "html_url": format!("https://forge.example/{REPO}/issues/{}", it.number)});
        match &it.pull {
            Some(p) if pulls_endpoint => {
                v["head"] = json!({"ref": p.head});
                v["base"] = json!({"ref": p.base});
                v["draft"] = json!(p.draft);
                v["merged_at"] = Value::Null;
            }
            Some(_) => v["pull_request"] = json!({"merged_at": null}),
            None if flavour == Flavour::Gitea => v["pull_request"] = Value::Null,
            None => {}
        }
        v
    }

    fn note_json(&self, flavour: Flavour, n: &Note) -> Value {
        if flavour == Flavour::Gitlab {
            return json!({"id": n.id, "body": n.body, "author": {"username": n.author}, "created_at": n.created, "updated_at": n.created, "system": false});
        }
        json!({"id": n.id, "body": n.body, "user": {"login": n.author}, "created_at": n.created, "updated_at": n.created, "html_url": format!("https://forge.example/{REPO}/issues/{}#issuecomment-{}", n.number, n.id)})
    }

    fn reaction_json(&self, flavour: Flavour, r: &Reaction) -> Value {
        match flavour {
            Flavour::Github => json!({"id": r.id, "content": r.content, "user": {"login": r.user}}),
            Flavour::Gitea => json!({"content": r.content, "user": {"login": r.user}}),
            Flavour::Gitlab => {
                let name = match r.content.as_str() {
                    "+1" => "thumbsup",
                    "-1" => "thumbsdown",
                    "laugh" => "laughing",
                    "hooray" => "tada",
                    other => other,
                };
                json!({"id": r.id, "name": name, "user": {"username": r.user}})
            }
        }
    }

    /// A page of `all` as the request's query asks for it, with the headers that say there is another one.
    fn page(&self, flavour: Flavour, all: Vec<Value>, query: &str) -> Answer {
        let asked = query_of(query, "per_page").or_else(|| query_of(query, "limit")).and_then(|n| n.parse().ok()).unwrap_or(30usize);
        let size = asked.min(self.cap.unwrap_or(usize::MAX)).max(1);
        let page: usize = query_of(query, "page").and_then(|p| p.parse().ok()).unwrap_or(1).max(1);
        let more = all.len() > page * size;
        let items: Vec<Value> = all.into_iter().skip((page - 1) * size).take(size).collect();
        let mut headers = vec![];
        if flavour == Flavour::Gitlab {
            headers.push(Header { name: "X-Next-Page".into(), value: if more { (page + 1).to_string() } else { String::new() } });
        } else if more {
            headers.push(Header { name: "Link".into(), value: format!("<https://forge.example/page={}>; rel=\"next\"", page + 1) });
        }
        (200, Value::Array(items), headers)
    }
}

fn not_found() -> Answer {
    (404, json!({"message": "Not Found"}), vec![])
}

fn done(status: u16, v: Value) -> Answer {
    (status, v, vec![])
}

impl WriteFake {
    /// The comments, reactions and items below `/issues/{n}` (GitHub, Gitea) or `/issues/{iid}` and `/merge_requests/{iid}` (GitLab) with their sub-routes.
    fn item_routes(&self, s: &mut State, method: &str, n: u64, sub: &[&str], query: &str, body: &Value) -> Answer {
        let flavour = self.flavour;
        if s.items.iter().all(|i| i.number != n) {
            return not_found();
        }
        match (method, sub) {
            ("GET", []) => {
                let it = s.items.iter().find(|i| i.number == n).expect("checked");
                done(200, s.item_json(flavour, it, flavour != Flavour::Github))
            }
            ("GET", ["comments"] | ["notes"]) => {
                let mut notes: Vec<&Note> = s.notes.iter().filter(|x| x.number == n).collect();
                if flavour == Flavour::Gitlab && query_of(query, "sort").as_deref() == Some("desc") {
                    notes.reverse();
                }
                let since = query_of(query, "since").map(|t| decoded(&t));
                let all = notes.iter().filter(|x| since.as_ref().is_none_or(|t| x.created >= *t)).map(|x| s.note_json(flavour, x)).collect();
                s.page(flavour, all, query)
            }
            ("POST", ["comments"] | ["notes"]) => {
                let id = s.next;
                s.next += 1;
                let note = Note { id, number: n, body: text_of(body, "body"), author: OWN.into(), created: s.now.clone() };
                let v = s.note_json(flavour, &note);
                s.notes.push(note);
                done(201, v)
            }
            _ => self.reaction_routes(s, method, n, sub, query, body),
        }
    }

    fn reaction_routes(&self, s: &mut State, method: &str, n: u64, sub: &[&str], query: &str, body: &Value) -> Answer {
        let flavour = self.flavour;
        let (note, tail): (Option<u64>, &[&str]) = match sub {
            ["comments", id, rest @ ..] | ["notes", id, rest @ ..] => (number_of(id), rest),
            rest => (None, rest),
        };
        let rest = tail.to_vec();
        match (method, rest.as_slice()) {
            ("GET", ["reactions"] | ["award_emoji"]) => {
                let all: Vec<_> = s.reactions.iter().filter(|r| r.number == n && r.note == note).map(|r| s.reaction_json(flavour, r)).collect();
                if flavour == Flavour::Gitea && all.is_empty() {
                    done(200, Value::Null)
                } else {
                    s.page(flavour, all, query)
                }
            }
            ("POST", ["reactions"] | ["award_emoji"]) => {
                let wanted = text_of(body, if flavour == Flavour::Gitlab { "name" } else { "content" });
                let content = match wanted.as_str() {
                    "thumbsup" => "+1".to_string(),
                    "thumbsdown" => "-1".to_string(),
                    "laughing" => "laugh".to_string(),
                    "tada" => "hooray".to_string(),
                    other => other.to_string(),
                };
                if s.reactions.iter().any(|r| r.number == n && r.note == note && r.content == content && r.user == OWN) {
                    return (if flavour == Flavour::Gitlab { 404 } else { 200 }, json!({"message": "already there"}), vec![]);
                }
                let id = s.next;
                s.next += 1;
                let r = Reaction { id, number: n, note, content, user: OWN.into() };
                let v = s.reaction_json(flavour, &r);
                s.reactions.push(r);
                done(201, v)
            }
            ("DELETE", ["reactions"]) => {
                let content = text_of(body, "content");
                s.reactions.retain(|r| !(r.number == n && r.note == note && r.content == content && r.user == OWN));
                done(204, Value::Null)
            }
            ("DELETE", ["reactions", id] | ["award_emoji", id]) => {
                let id = number_of(id);
                s.reactions.retain(|r| Some(r.id) != id);
                done(204, Value::Null)
            }
            _ => not_found(),
        }
    }

    /// The routes of GitHub and of Gitea below `/repos/{owner}/{name}`.
    fn gh_routes(&self, s: &mut State, method: &str, rest: &[&str], query: &str, body: &Value) -> Answer {
        let flavour = self.flavour;
        match (method, rest) {
            ("GET", ["labels"]) => {
                let all = s.labels.iter().map(|(_, n)| s.label_json(n)).collect();
                s.page(flavour, all, query)
            }
            ("POST", ["issues"]) => {
                let labels = s.label_names(body.get("labels").unwrap_or(&Value::Null));
                let n = s.now_item(&text_of(body, "title"), &text_of(body, "body"), labels, None);
                let it = s.items.iter().find(|i| i.number == n).expect("just added");
                done(201, s.item_json(flavour, it, false))
            }
            ("GET", ["issues"]) => {
                let creator = query_of(query, "creator").or_else(|| query_of(query, "created_by")).map(|c| decoded(&c));
                let since = query_of(query, "since").map(|t| decoded(&t));
                let plain_only = query_of(query, "type").as_deref() == Some("issues");
                let all = s.items.iter().filter(|i| creator.as_ref().is_none_or(|c| i.author == *c) && since.as_ref().is_none_or(|t| i.created >= *t) && !(plain_only && i.pull.is_some())).map(|i| s.item_json(flavour, i, false)).collect();
                s.page(flavour, all, query)
            }
            ("PUT", ["issues", n, "labels"]) => {
                let Some(n) = number_of(n) else { return not_found() };
                let labels = s.label_names(body.get("labels").unwrap_or(&Value::Null));
                match s.items.iter_mut().find(|i| i.number == n) {
                    Some(it) => it.labels = labels,
                    None => return not_found(),
                }
                done(200, json!([]))
            }
            ("PATCH", ["issues", n] | ["pulls", n]) => {
                let Some(n) = number_of(n) else { return not_found() };
                let pulls = rest[0] == "pulls";
                let Some(it) = s.items.iter_mut().find(|i| i.number == n) else { return not_found() };
                it.open = text_of(body, "state") != "closed";
                let it = s.items.iter().find(|i| i.number == n).expect("found");
                done(200, s.item_json(flavour, it, pulls))
            }
            ("POST", ["pulls"]) => {
                if flavour == Flavour::Gitea && body.get("draft").is_some() {
                    return (422, json!({"message": "draft is not a field of a pull request"}), vec![]);
                }
                let pull = Pull { head: text_of(body, "head"), base: text_of(body, "base"), draft: body.get("draft").and_then(Value::as_bool) == Some(true) };
                let n = s.now_item(&text_of(body, "title"), &text_of(body, "body"), vec![], Some(pull));
                let it = s.items.iter().find(|i| i.number == n).expect("just added");
                done(201, s.item_json(flavour, it, true))
            }
            ("GET", ["pulls"]) => {
                let all = s.items.iter().filter(|i| i.pull.is_some() && i.open).map(|i| s.item_json(flavour, i, true)).collect();
                s.page(flavour, all, query)
            }
            ("GET", ["pulls", n]) => match number_of(n).and_then(|n| s.items.iter().find(|i| i.number == n && i.pull.is_some())) {
                Some(it) => done(200, s.item_json(flavour, it, true)),
                None => not_found(),
            },
            (_, ["issues", "comments", id, tail @ ..]) => {
                let sub: Vec<&str> = std::iter::once("comments").chain(std::iter::once(*id)).chain(tail.iter().copied()).collect();
                let owner = s.notes.iter().find(|x| number_of(id) == Some(x.id)).map(|x| x.number);
                match owner {
                    Some(n) => self.reaction_routes(s, method, n, &sub, query, body),
                    None => not_found(),
                }
            }
            (_, ["issues", n, tail @ ..]) => match number_of(n) {
                Some(n) => self.item_routes(s, method, n, tail, query, body),
                None => not_found(),
            },
            _ => not_found(),
        }
    }

    /// The labels of the organisation that owns the repository (Gitea and Forgejo): a 404 for a person, the status of `fail_org_labels` when it is set.
    fn org_routes(&self, s: &State, query: &str) -> Answer {
        if let Some(code) = s.org_fault {
            return (code, json!({"message": "the pretend forge cannot read the labels of the organisation"}), vec![]);
        }
        match &s.org_labels {
            Some(list) => s.page(self.flavour, list.iter().map(|(id, n)| json!({"id": id, "name": n, "color": "ededed"})).collect(), query),
            None => not_found(),
        }
    }

    /// The routes of GitLab below `/projects/{id}`.
    fn gl_routes(&self, s: &mut State, method: &str, rest: &[&str], query: &str, body: &Value) -> Answer {
        let flavour = self.flavour;
        match (method, rest) {
            ("GET", ["labels"]) => {
                let all = s.labels.iter().map(|(id, n)| json!({"id": id, "name": n})).collect();
                s.page(flavour, all, query)
            }
            ("POST", ["issues"] | ["merge_requests"]) => {
                let labels = s.label_names(body.get("labels").unwrap_or(&Value::Null));
                let title = text_of(body, "title");
                let pull = (rest[0] == "merge_requests").then(|| Pull { head: text_of(body, "source_branch"), base: text_of(body, "target_branch"), draft: title.starts_with("Draft:") });
                let n = s.now_item(&title, &text_of(body, "description"), labels, pull);
                let it = s.items.iter().find(|i| i.number == n).expect("just added");
                done(201, s.item_json(flavour, it, true))
            }
            ("GET", ["issues"] | ["merge_requests"]) => {
                let author = query_of(query, "author_username").map(|c| decoded(&c));
                let since = query_of(query, "created_after").map(|t| decoded(&t));
                let pulls = rest[0] == "merge_requests";
                let head = query_of(query, "source_branch").map(|c| decoded(&c));
                let all = s
                    .items
                    .iter()
                    .filter(|i| i.pull.is_some() == pulls && author.as_ref().is_none_or(|c| i.author == *c) && since.as_ref().is_none_or(|t| i.created >= *t) && head.as_ref().is_none_or(|h| i.pull.as_ref().is_some_and(|p| p.head == *h)))
                    .map(|i| s.item_json(flavour, i, true))
                    .collect();
                s.page(flavour, all, query)
            }
            ("PUT", ["issues", n] | ["merge_requests", n]) => {
                let Some(n) = number_of(n) else { return not_found() };
                let labels = body.get("labels").map(|l| s.label_names(l));
                let Some(it) = s.items.iter_mut().find(|i| i.number == n) else { return not_found() };
                match text_of(body, "state_event").as_str() {
                    "close" => it.open = false,
                    "reopen" => it.open = true,
                    _ => {}
                }
                if let Some(labels) = labels {
                    it.labels = labels;
                }
                let it = s.items.iter().find(|i| i.number == n).expect("found");
                done(200, s.item_json(flavour, it, true))
            }
            (_, ["issues", n, tail @ ..] | ["merge_requests", n, tail @ ..]) => match number_of(n) {
                Some(n) => self.item_routes(s, method, n, tail, query, body),
                None => not_found(),
            },
            _ => not_found(),
        }
    }

    /// The answer to one request.
    pub fn respond(&self, req: &HttpRequest) -> Result<HttpResponse, RpcError> {
        let Some(target) = req.url.strip_prefix(self.flavour.api()) else { return Err(RpcError::new(INTERNAL_ERROR, "the account may not connect to this address: it is not granted")) };
        let mut s = lock(&self.state);
        s.log.push(Logged { method: req.method.clone(), target: target.to_string(), body: req.body.clone().unwrap_or_default(), follow: req.follow, headers: req.headers.iter().map(|h| h.name.to_ascii_lowercase()).collect() });
        let fault = if req.method == "GET" { None } else { s.fault.take() };
        match &fault {
            Some(Fault::Status(code)) => return Ok(reply(*code, &json!({"message": "refused by the pretend forge"}).to_string(), vec![])),
            Some(Fault::Network(why)) => return Err(RpcError::new(INTERNAL_ERROR, *why)),
            _ => {}
        }
        if req.method == "GET" {
            let seen = s.reads;
            s.reads += 1;
            if let Some((working, code)) = s.read_fault {
                if seen >= working {
                    return Ok(reply(code, &json!({"message": "the pretend forge cannot read now"}).to_string(), vec![]));
                }
            }
        }
        let body: Value = serde_json::from_str(req.body.as_deref().unwrap_or("")).unwrap_or(Value::Null);
        let (path, query) = target.split_once('?').unwrap_or((target, ""));
        let parts: Vec<&str> = path.trim_start_matches('/').split('/').collect();
        let (status, value, headers) = match (self.flavour, parts.as_slice()) {
            (_, ["user"]) => done(200, if self.flavour == Flavour::Gitlab { json!({"username": OWN}) } else { json!({"login": OWN}) }),
            (Flavour::Gitlab, ["projects", project, rest @ ..]) if decoded(project) == REPO => self.gl_routes(&mut s, &req.method, rest, query, &body),
            (Flavour::Github | Flavour::Gitea, ["repos", owner, name, rest @ ..]) if format!("{owner}/{name}") == REPO => self.gh_routes(&mut s, &req.method, rest, query, &body),
            (Flavour::Gitea, ["orgs", owner, "labels"]) if REPO.split('/').next() == Some(*owner) => self.org_routes(&s, query),
            _ => not_found(),
        };
        match fault {
            Some(Fault::LostAnswer(why)) => Err(RpcError::new(INTERNAL_ERROR, why)),
            Some(Fault::StoredThen(code)) => Ok(reply(code, &json!({"message": "the pretend forge failed after it stored the write"}).to_string(), vec![])),
            Some(Fault::Garbled) => Ok(reply(201, "<html>not json</html>", vec![])),
            _ if req.method == "GET" && status == 200 => {
                // an `ETag` on every read and a 304 for the same one back, like the forges do (the refresh of a cached entry asks with it)
                let text = value.to_string();
                let etag = format!("W/\"{:016x}\"", text.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)));
                if req.headers.iter().any(|h| h.name.eq_ignore_ascii_case("if-none-match") && h.value == etag) {
                    return Ok(reply(304, "", vec![Header { name: "ETag".into(), value: etag }]));
                }
                let mut headers = headers;
                headers.push(Header { name: "ETag".into(), value: etag });
                Ok(reply(status, &text, headers))
            }
            _ => Ok(reply(status, &if value.is_null() { String::new() } else { value.to_string() }, headers)),
        }
    }
}

fn reply(status: u16, body: &str, headers: Vec<Header>) -> HttpResponse {
    HttpResponse { status, headers, body_base64: base64::engine::general_purpose::STANDARD.encode(body), blob: None, large: None, tail_of: None }
}

impl Net for WriteFake {
    fn http(&self, request: &HttpRequest) -> Result<HttpResponse, RpcError> {
        self.respond(request)
    }

    fn notify(&self, _method: &str, _params: Value) {}

    fn wait(&self, duration: Duration) {
        lock(&self.state).waits.push(duration);
    }
}
