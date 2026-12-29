//! A fake host that records what the add-on asks of it (EXT-109) and answers as the real host does: `http/request` from the
//! pretend Zammad server with the token added the way EXT-094 says (the add-on sends none), `vault/propose` accepted
//! after the same checks the host makes (`Validate`) and kept as the note's identity, list keys and dates that
//! `vault/list` then answers (the add-on learns nothing else of a note, EXT-102), `vault/retire` carried out on that list,
//! and `vault/state`. It knows the two families of the add-on (EXT-112): the tickets, the main family, and the contacts, whose
//! notes it keeps by their identity keys `zammad-account` and `zammad-user-id` in a list of their own, so a proposal for a contact
//! and a ticket of the same number are two notes. It stands in for the host in the crate's tests and, behind the `fake` feature, in the host-side suite.
//!
//! The recording, the refusals, the cancelling, the waits, the progress, `vault/state` and the host's side of a wire are the SDK's fake
//! host (`shale_addon_sdk::testing::FakeHost`, EXT-251, EXT-254); this one wraps it and derefs to it, so a test reads `host.calls`,
//! `host.refuse`, `host.cancelled`, `host.waits`, `host.progress`, `host.state` and sets `host.cancel_at_step` as on the SDK's. What stays
//! here is Zammad: the pretend server, the vault bookkeeping of two families, the spool of a big answer and what a test does to it.

use crate::fake_server::{FakeZammad, TOKEN};
use crate::state::Document;
use serde_json::Value;
use sha2::{Digest, Sha256};
use shale_addon_sdk::host::Host;
use shale_addon_sdk::serve::Wire;
use shale_addon_sdk::testing::FakeHost as SdkHost;
use shale_source_protocol::framing::{Id, Message, RpcError, INTERNAL_ERROR, INVALID_PARAMS, METHOD_NOT_FOUND};
use shale_source_protocol::validate::Validate;
use shale_source_protocol::{join_entries, split_entry};
use shale_source_protocol::{
    methods, Header, HttpChunk, HttpRead, HttpRequest, HttpResponse, KeyValue, LargeBody, LayoutKey, LayoutProposal, ListedNote, ProposeStatus, RetireMode, VaultList, VaultListed, VaultPropose, VaultProposed, VaultRetire, VaultRetired,
};
use std::collections::HashMap;
use std::ops::{Deref, DerefMut};
use std::time::Duration;

/// How many notes a page of `vault/list` holds, unless a test says otherwise.
const PAGE: usize = 1000;

/// What a test does to a big answer before the add-on reads it (EXT-110): the host of the add-on would never, so the
/// add-on's own checks of size and hash are what the test looks at.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Damage {
    #[default]
    None,
    /// one byte of the body differs
    Flip,
    /// the body ends early, with `eof` set
    Cut,
}

/// The methods this fake answers itself; every other method (`vault/state`, `progress`, ...) is the SDK's fake host's.
const OWN_METHODS: [&str; 5] = [methods::HTTP_REQUEST, methods::HTTP_READ, methods::VAULT_LIST, methods::VAULT_PROPOSE, methods::VAULT_RETIRE];

/// The host as the add-on's tests and the host-side suite see it. It derefs to the SDK's fake host, which holds `calls`, `refuse`,
/// `cancelled`, `cancel_after`, `cancel_at_step`, `waits`, `progress` and `state`.
pub struct FakeHost {
    base: SdkHost,
    /// the pretend server that answers `http/request`
    pub zammad: FakeZammad,
    /// the token the real host would add as `Authorization: Token token=…` (EXT-094)
    pub token: String,
    /// every `http/request` as the add-on sent it, before the host added the credentials
    pub sent: Vec<HttpRequest>,
    /// the notes of the account as `vault/list` shows them
    pub notes: Vec<ListedNote>,
    /// the notes of the family `contact` as `vault/list` shows them
    pub contact_notes: Vec<ListedNote>,
    /// the proposals the add-on made, in order, of every family
    pub proposals: Vec<VaultPropose>,
    /// the retirements the add-on asked for, in order
    pub retired: Vec<VaultRetire>,
    /// `conflicts` and `files_skipped` of every `vault/propose` answer
    pub conflicts: u32,
    pub files_skipped: u32,
    /// how many notes a page of `vault/list` holds
    pub page_size: usize,
    /// Whether the host keeps an answer over one line for `http/read` (the feature `http-read`, EXT-110); when false a
    /// big answer comes whole, as it did before the feature.
    pub large_answers: bool,
    /// The big answers kept for `http/read`, by handle.
    pub large: HashMap<u64, Vec<u8>>,
    /// `(handle, offset)` of every `http/read`, in order.
    pub reads: Vec<(u64, u64)>,
    /// What is done to a big answer when it is read.
    pub damage: Damage,
}

impl Default for FakeHost {
    fn default() -> FakeHost {
        FakeHost {
            base: {
                let mut base = SdkHost::new();
                base.caches = vec!["cursors".into()];
                base
            },
            zammad: FakeZammad::new(),
            token: TOKEN.into(),
            sent: Vec::new(),
            notes: Vec::new(),
            contact_notes: Vec::new(),
            proposals: Vec::new(),
            retired: Vec::new(),
            conflicts: 0,
            files_skipped: 0,
            page_size: PAGE,
            large_answers: true,
            large: HashMap::new(),
            reads: Vec::new(),
            damage: Damage::None,
        }
    }
}

/// The family of the contact notes, as the manifest declares it.
const FAMILY: &str = crate::people::FAMILY;

/// The `vault/list` entry of a contact note: its identity keys.
fn contact_entry(account: &str, id: u64) -> ListedNote {
    let keys = vec![LayoutKey { key: "zammad-account".into(), value: KeyValue::Text(account.into()) }, LayoutKey { key: "zammad-user-id".into(), value: KeyValue::Number(id.into()) }];
    ListedNote { keys, created: None, modified: None }
}

fn is_contact(n: &ListedNote, id: &str) -> bool {
    key(&n.keys, "zammad-user-id").is_some_and(|v| text_of(v) == id)
}

fn bad(method: &str, e: impl std::fmt::Display) -> RpcError {
    RpcError::new(INVALID_PARAMS, format!("{method}: {e}"))
}

fn key<'a>(keys: &'a [LayoutKey], name: &str) -> Option<&'a KeyValue> {
    keys.iter().find(|k| k.key == name).map(|k| &k.value)
}

/// The text of a key as the host reads it back from a note.
fn text_of(v: &KeyValue) -> String {
    match v {
        KeyValue::Text(s) | KeyValue::Quoted(s) => s.clone(),
        KeyValue::Number(n) => n.to_string(),
        KeyValue::Bool(b) => b.to_string(),
        KeyValue::List(l) => l.join(", "),
        KeyValue::Link(_) | KeyValue::Links(_) | KeyValue::Unknown => String::new(),
    }
}

impl FakeHost {
    pub fn new() -> FakeHost {
        FakeHost::default()
    }

    /// What the host holds of a document of `account` in `vault`, as the add-on would read it.
    pub fn stored<T: Document>(&self, account: &str, vault: &str) -> T {
        let held = self.base.documents.get(&(Some(account.to_string()), Some(vault.to_string()), T::NAME.to_string())).cloned().unwrap_or_default();
        T::from_values(join_entries(held).expect("whole entries")).expect("a document of this kind")
    }

    /// Puts `value` in place of what the host holds.
    pub fn store<T: Document>(&mut self, account: &str, vault: &str, value: T) {
        let entries = value.to_values().expect("entries").into_iter().flat_map(|(k, v)| split_entry(&k, v)).collect();
        self.base.documents.insert((Some(account.to_string()), Some(vault.to_string()), T::NAME.to_string()), entries);
    }

    /// The `vault/list` entry of the ticket `id`.
    pub fn note(&self, id: u64) -> Option<&ListedNote> {
        self.notes.iter().find(|n| key(&n.keys, "zammad-id").is_some_and(|v| text_of(v) == id.to_string()))
    }

    /// The last proposal made for the ticket `id`.
    pub fn last_proposal(&self, id: u64) -> Option<&LayoutProposal> {
        self.proposals.iter().rev().find(|p| p.family.is_none() && p.id == id.to_string()).and_then(|p| p.layout.as_ref())
    }

    /// Every `vault/propose` made for the ticket `id`.
    pub fn proposals_of(&self, id: u64) -> Vec<&VaultPropose> {
        self.proposals.iter().filter(|p| p.family.is_none() && p.id == id.to_string()).collect()
    }

    /// The proposals for tickets, in order: the main family.
    pub fn ticket_proposals(&self) -> Vec<&VaultPropose> {
        self.proposals.iter().filter(|p| p.family.is_none()).collect()
    }

    /// The proposals for contacts, in order.
    pub fn contact_proposals(&self) -> Vec<&VaultPropose> {
        self.proposals.iter().filter(|p| p.family.as_deref() == Some(FAMILY)).collect()
    }

    /// The last proposal made for the contact of the Zammad user `id`.
    pub fn last_contact(&self, id: u64) -> Option<&LayoutProposal> {
        self.contact_proposals().into_iter().rev().find(|p| p.id == id.to_string()).and_then(|p| p.layout.as_ref())
    }

    /// A contact note of the user `id` that the vault already has, as `vault/list` shows it.
    pub fn add_contact(&mut self, account: &str, id: u64) {
        self.contact_notes.push(contact_entry(account, id));
    }

    /// A note as `vault/list` shows it: the identity keys and the list keys (EXT-102).
    pub fn add_note(&mut self, account: &str, id: u64, updated_at: &str, queries: &[&str]) {
        let keys = vec![
            LayoutKey { key: "zammad-account".into(), value: KeyValue::Text(account.into()) },
            LayoutKey { key: "zammad-id".into(), value: KeyValue::Number(id.into()) },
            LayoutKey { key: "zammad-updated-at".into(), value: KeyValue::Text(updated_at.into()) },
            LayoutKey { key: "zammad-queries".into(), value: KeyValue::List(queries.iter().map(|q| q.to_string()).collect()) },
        ];
        self.notes.push(ListedNote { keys, created: None, modified: None });
    }

    /// What the host does with a layout proposal: it finds the note by its identity keys, makes it when it is new, and from now on
    /// lists its updated-at and its queries (the union of the note's and the proposal's, compared without case).
    fn apply(&mut self, account: &str, p: &VaultPropose) {
        let Some(layout) = &p.layout else { return };
        if p.family.as_deref() == Some(FAMILY) {
            if !self.contact_notes.iter().any(|n| is_contact(n, &p.id)) {
                self.contact_notes.push(contact_entry(account, p.id.parse().unwrap_or(0)));
            }
            return;
        }
        let all: Vec<&LayoutKey> = layout.keys.iter().chain(&layout.late_keys).collect();
        let id = p.id.clone();
        let at = self.notes.iter().position(|n| key(&n.keys, "zammad-id").is_some_and(|v| text_of(v) == id));
        let at = at.unwrap_or_else(|| {
            let keys = vec![LayoutKey { key: "zammad-account".into(), value: KeyValue::Text(account.into()) }, LayoutKey { key: "zammad-id".into(), value: KeyValue::Number(id.parse::<u64>().unwrap_or(0).into()) }];
            self.notes.push(ListedNote { keys, created: None, modified: None });
            self.notes.len() - 1
        });
        let note = &mut self.notes[at];
        for k in all {
            if !matches!(k.key.as_str(), "zammad-updated-at" | "zammad-queries" | "zammad-anonymized" | "zammad-state-type") {
                continue;
            }
            let value = match (&k.value, note.keys.iter().find(|n| n.key == k.key)) {
                (KeyValue::List(new), Some(LayoutKey { value: KeyValue::List(old), .. })) => {
                    let mut union = old.clone();
                    union.extend(new.iter().filter(|n| !old.iter().any(|o| o.eq_ignore_ascii_case(n))).cloned());
                    KeyValue::List(union)
                }
                (v, _) => v.clone(),
            };
            note.keys.retain(|n| n.key != k.key);
            note.keys.push(LayoutKey { key: k.key.clone(), value });
        }
    }

    /// What the host does with an answer over one line when the add-on listed `http-read` (EXT-110): keeps the body and answers
    /// with the handle, the size and the hash.
    fn keep_if_large(&mut self, mut answer: HttpResponse) -> HttpResponse {
        use base64::Engine as _;
        if !self.large_answers || answer.body_base64.len() <= 4 * (512 * 1024usize).div_ceil(3) {
            return answer;
        }
        let body = base64::engine::general_purpose::STANDARD.decode(answer.body_base64.as_bytes()).unwrap_or_default();
        if body.len() <= 512 * 1024 {
            return answer;
        }
        let handle = self.large.len() as u64 + self.reads.len() as u64 + 1;
        let sha256: String = Sha256::digest(&body).iter().map(|b| format!("{b:02x}")).collect();
        answer.large = Some(LargeBody { handle, size: body.len() as u64, sha256 });
        answer.body_base64 = String::new();
        self.large.insert(handle, body);
        answer
    }

    fn answer(&mut self, method: &str, params: Value) -> Result<Value, RpcError> {
        match method {
            methods::HTTP_REQUEST => {
                let mut request: HttpRequest = serde_json::from_value(params).map_err(|e| bad(method, e))?;
                request.validate().map_err(|e| bad(method, e))?;
                self.sent.push(request.clone());
                request.headers.push(Header { name: "Authorization".into(), value: format!("Token token={}", self.token) });
                let answer = self.zammad.handle(&request).map_err(|e| RpcError::new(INTERNAL_ERROR, e))?;
                Ok(serde_json::to_value(self.keep_if_large(answer)).unwrap_or(Value::Null))
            }
            methods::HTTP_READ => {
                let p: HttpRead = serde_json::from_value(params).map_err(|e| bad(method, e))?;
                self.reads.push((p.handle, p.offset));
                let Some(body) = self.large.get(&p.handle) else { return Err(bad(method, "handle is not an answer that is still kept")) };
                let mut body = body.clone();
                if p.offset >= body.len() as u64 {
                    return Err(bad(method, "offset is at or past the end"));
                }
                match self.damage {
                    Damage::None => {}
                    Damage::Flip => body[0] ^= 1,
                    Damage::Cut => body.truncate(body.len() - 7),
                }
                let from = p.offset as usize;
                let to = (from + shale_source_protocol::MAX_READ_CHUNK).min(body.len());
                let eof = to == body.len();
                if eof && self.damage == Damage::None {
                    self.large.remove(&p.handle);
                }
                use base64::Engine as _;
                let chunk = HttpChunk { data_base64: base64::engine::general_purpose::STANDARD.encode(&body[from.min(to)..to]), eof };
                chunk.validate().map_err(|e| bad(method, e))?;
                Ok(serde_json::to_value(chunk).unwrap_or(Value::Null))
            }
            methods::VAULT_LIST => {
                let p: VaultList = serde_json::from_value(params).map_err(|e| bad(method, e))?;
                p.validate().map_err(|e| bad(method, e))?;
                let all = match p.family.as_deref() {
                    None => &self.notes,
                    Some(FAMILY) => &self.contact_notes,
                    Some(other) => return Err(bad(method, format!("no family {other:?}"))),
                };
                let from = p.cursor.as_deref().and_then(|c| c.parse::<usize>().ok()).unwrap_or(0);
                let size = self.page_size.max(1);
                let mine = |n: &&ListedNote| key(&n.keys, "zammad-account").is_none_or(|a| text_of(a) == p.account);
                let notes: Vec<ListedNote> = all.iter().filter(mine).skip(from).take(size).cloned().collect();
                let next = (from + size < all.iter().filter(mine).count()).then(|| (from + size).to_string());
                let listed = VaultListed { notes, next };
                listed.validate().map_err(|e| bad(method, e))?;
                Ok(serde_json::to_value(listed).unwrap_or(Value::Null))
            }
            methods::VAULT_PROPOSE => {
                let p: VaultPropose = serde_json::from_value(params).map_err(|e| bad(method, e))?;
                p.validate().map_err(|e| bad(method, e))?;
                self.apply(&p.account.clone(), &p);
                self.proposals.push(p);
                Ok(serde_json::to_value(VaultProposed { status: ProposeStatus::Queued, conflicts: self.conflicts, files_skipped: self.files_skipped }).unwrap_or(Value::Null))
            }
            methods::VAULT_RETIRE => {
                let p: VaultRetire = serde_json::from_value(params).map_err(|e| bad(method, e))?;
                p.validate().map_err(|e| bad(method, e))?;
                if p.family.as_deref() == Some(FAMILY) {
                    let at = self.contact_notes.iter().position(|n| is_contact(n, &p.id));
                    if let (Some(at), RetireMode::Trash) = (at, &p.mode) {
                        self.contact_notes.remove(at);
                    }
                    self.retired.push(p);
                    return Ok(serde_json::to_value(VaultRetired { found: at.is_some() }).unwrap_or(Value::Null));
                }
                let at = self.notes.iter().position(|n| key(&n.keys, "zammad-id").is_some_and(|v| text_of(v) == p.id));
                if let Some(at) = at {
                    match &p.mode {
                        RetireMode::Trash => {
                            self.notes.remove(at);
                        }
                        _ => {
                            let mark = p.text.as_ref().and_then(|t| key(&t.keys, "zammad-anonymized").cloned());
                            if let Some(mark) = mark {
                                self.notes[at].keys.retain(|k| k.key != "zammad-anonymized");
                                self.notes[at].keys.push(LayoutKey { key: "zammad-anonymized".into(), value: mark });
                            }
                        }
                    }
                }
                self.retired.push(p);
                Ok(serde_json::to_value(VaultRetired { found: at.is_some() }).unwrap_or(Value::Null))
            }
            other => Err(RpcError::new(METHOD_NOT_FOUND, format!("no method {other}"))),
        }
    }

    /// The host's side of a real connection to the helper: sends `method` and answers what the helper asks meanwhile, until its answer comes.
    pub fn request_over(&mut self, wire: &mut impl Wire, id: i64, method: &str, params: Value) -> Result<Value, RpcError> {
        wire.send(&Message::request(id, method, params)).map_err(|e| RpcError::new(INTERNAL_ERROR, e.to_string()))?;
        loop {
            match wire.recv() {
                Ok(Some(Message::Response(r))) if r.id == Id::Number(id) => return r.outcome,
                Ok(Some(Message::Request(r))) => {
                    let reply = match self.call(&r.method, r.params) {
                        Ok(v) => Message::ok(r.id, v),
                        Err(e) => Message::err(r.id, e),
                    };
                    wire.send(&reply).map_err(|e| RpcError::new(INTERNAL_ERROR, e.to_string()))?;
                }
                Ok(Some(Message::Notification(n))) => self.notify(&n.method, n.params),
                Ok(Some(Message::Response(_))) => {}
                Ok(None) => return Err(RpcError::new(INTERNAL_ERROR, "the helper closed the connection")),
                Err(e) => return Err(RpcError::new(INTERNAL_ERROR, e.to_string())),
            }
        }
    }
}

impl Deref for FakeHost {
    type Target = SdkHost;

    fn deref(&self) -> &SdkHost {
        &self.base
    }
}

impl DerefMut for FakeHost {
    fn deref_mut(&mut self) -> &mut SdkHost {
        &mut self.base
    }
}

impl Host for FakeHost {
    fn call(&mut self, method: &str, params: Value) -> Result<Value, RpcError> {
        if !OWN_METHODS.contains(&method) {
            return self.base.call(method, params);
        }
        self.base.calls.push((method.to_string(), params.clone()));
        // (the SDK's fake host looks at `cancel_after` for the calls it answers itself)
        if self.base.cancel_after.as_ref().is_some_and(|(m, n)| self.base.count(m) >= *n) {
            self.base.cancelled = true;
        }
        match self.base.refuse.get(method) {
            Some(e) => Err(e.clone()),
            None => self.answer(method, params),
        }
    }

    fn notify(&mut self, method: &str, params: Value) {
        self.base.notify(method, params);
    }

    fn cancelled(&mut self) -> bool {
        self.base.cancelled()
    }

    fn wait(&mut self, duration: Duration) {
        self.base.wait(duration);
    }
}
