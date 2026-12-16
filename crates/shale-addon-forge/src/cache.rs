//! The in-memory cache of the helper (FRG-101 to FRG-104, FRG-107, FRG-111): an LRU of at most 2,000 entries and 32 MB (counted by the size of the stored answers). The
//! cache only stores and evicts; whether an entry is fresh, and what to do with a stale one, is the engine's. Nothing is kept on disk: a stopped helper has no live data.

use shale_source_protocol::{ForgeCommentsAnswer, ForgeItemDetail, ForgeListAnswer, ForgeReposAnswer, ForgeRunAnswer, ForgeRunsAnswer, ForgeStatusesAnswer};
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

/// The most entries of the cache (FRG-103).
pub const MAX_ENTRIES: usize = 2_000;
/// The most bytes of the cache (FRG-103).
pub const MAX_BYTES: usize = 32 * 1024 * 1024;

/// What a forge says of the open issues and pull requests of one repository (#1417); a count that is none is not known.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RepoCounts {
    pub issues: Option<u32>,
    pub pulls: Option<u32>,
}

/// What an entry holds: an answer of the protocol, stored without its `stale` and `fetched_at` (the engine says them when it serves it), so two answers compare equal
/// when the data is the same.
#[derive(Debug, Clone, PartialEq)]
pub enum Payload {
    Repos(ForgeReposAnswer),
    List(ForgeListAnswer),
    Detail(Box<ForgeItemDetail>),
    Comments(ForgeCommentsAnswer),
    Runs(ForgeRunsAnswer),
    Run(ForgeRunAnswer),
    Statuses(ForgeStatusesAnswer),
    Search(ForgeListAnswer),
    Counts(RepoCounts),
}

impl Payload {
    /// The size of the stored answer, as its JSON.
    pub fn size(&self) -> usize {
        let of = |r: serde_json::Result<String>| r.map_or(0, |s| s.len());
        match self {
            Payload::Repos(a) => of(serde_json::to_string(a)),
            Payload::List(a) | Payload::Search(a) => of(serde_json::to_string(a)),
            Payload::Detail(a) => of(serde_json::to_string(a)),
            Payload::Comments(a) => of(serde_json::to_string(a)),
            Payload::Runs(a) => of(serde_json::to_string(a)),
            Payload::Run(a) => of(serde_json::to_string(a)),
            Payload::Statuses(a) => of(serde_json::to_string(a)),
            Payload::Counts(_) => std::mem::size_of::<RepoCounts>(),
        }
    }
}

/// One answer with what the engine needs to judge it.
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub payload: Payload,
    /// The forge's `ETag` of the answer, for `If-None-Match` (FRG-107).
    pub etag: Option<String>,
    /// When the answer came from the forge (milliseconds since 1970).
    pub fetched_ms: u64,
    pub ttl_ms: u64,
    /// The key the host knows this entry by, for `forge/changed` (EXT-304).
    pub public_key: String,
    pub size: usize,
}

impl Entry {
    pub fn new(payload: Payload, etag: Option<String>, fetched_ms: u64, ttl_ms: u64, public_key: String) -> Entry {
        let size = payload.size();
        Entry { payload, etag, fetched_ms, ttl_ms, public_key, size }
    }

    /// Whether the entry may be served without asking again (FRG-101).
    pub fn fresh(&self, now_ms: u64) -> bool {
        now_ms < self.fetched_ms.saturating_add(self.ttl_ms)
    }
}

/// The two limits of the cache.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    pub entries: usize,
    pub bytes: usize,
}

impl Default for Limits {
    fn default() -> Limits {
        Limits { entries: MAX_ENTRIES, bytes: MAX_BYTES }
    }
}

/// The LRU: every access takes a new tick, the entry with the lowest tick goes first.
#[derive(Debug)]
pub struct Cache {
    limits: Limits,
    map: HashMap<String, (Arc<Entry>, u64)>,
    order: BTreeMap<u64, String>,
    tick: u64,
    bytes: usize,
    /// Per account: how often entries of it were dropped on purpose (a write, a changed account). A fetch notes the number before its request leaves and keeps its answer in the
    /// cache only when the number is the same afterwards (FRG-104): an answer that was asked before a drop shows the state from before it.
    drops: HashMap<String, u64>,
}

/// The account a key belongs to: its first part (every key starts with `account/`).
fn account_of(key: &str) -> &str {
    key.split('/').next().unwrap_or("")
}

impl Cache {
    pub fn new(limits: Limits) -> Cache {
        Cache { limits, map: HashMap::new(), order: BTreeMap::new(), tick: 0, bytes: 0, drops: HashMap::new() }
    }

    /// How many drops of entries of the account of `key` there were so far; a fetch reads it before it asks the forge.
    pub fn generation(&self, key: &str) -> u64 {
        self.drops.get(account_of(key)).copied().unwrap_or(0)
    }

    fn dropped(&mut self, key_or_prefix: &str) {
        *self.drops.entry(account_of(key_or_prefix).to_string()).or_insert(0) += 1;
    }

    /// [`Cache::put`] when no entry of the account was dropped since `seen` (the check and the put are one step under the caller's lock); whether it was kept.
    pub fn put_since(&mut self, key: &str, entry: Entry, seen: u64) -> bool {
        self.generation(key) == seen && self.put(key, entry)
    }

    /// [`Cache::renew`] when nothing of the account was dropped since `seen`; whether it was done.
    pub fn renew_since(&mut self, key: &str, now_ms: u64, seen: u64) -> bool {
        let same = self.generation(key) == seen;
        if same {
            self.renew(key, now_ms);
        }
        same
    }

    /// [`Cache::defer`] when nothing of the account was dropped since `seen`.
    pub fn defer_since(&mut self, key: &str, now_ms: u64, retry_in_ms: u64, seen: u64) {
        if self.generation(key) == seen {
            self.defer(key, now_ms, retry_in_ms);
        }
    }

    pub fn len(&self) -> usize {
        self.map.len()
    }

    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    pub fn bytes(&self) -> usize {
        self.bytes
    }

    pub fn contains(&self, key: &str) -> bool {
        self.map.contains_key(key)
    }

    fn next_tick(&mut self) -> u64 {
        self.tick += 1;
        self.tick
    }

    /// The entry, which counts as just used.
    pub fn get(&mut self, key: &str) -> Option<Arc<Entry>> {
        let tick = self.next_tick();
        let (entry, old) = self.map.get_mut(key)?;
        self.order.remove(old);
        *old = tick;
        self.order.insert(tick, key.to_string());
        Some(Arc::clone(entry))
    }

    /// The entry without counting it as used.
    pub fn peek(&self, key: &str) -> Option<Arc<Entry>> {
        self.map.get(key).map(|(e, _)| Arc::clone(e))
    }

    /// Stores an entry; the least recently used go when a limit is passed. An answer bigger than the whole cache is not kept (FRG-103): the result says whether it was.
    pub fn put(&mut self, key: &str, entry: Entry) -> bool {
        self.remove(key);
        if entry.size > self.limits.bytes {
            return false;
        }
        let tick = self.next_tick();
        self.bytes += entry.size;
        self.order.insert(tick, key.to_string());
        self.map.insert(key.to_string(), (Arc::new(entry), tick));
        while self.map.len() > self.limits.entries || self.bytes > self.limits.bytes {
            let Some((_, oldest)) = self.order.pop_first() else { break };
            if let Some((gone, _)) = self.map.remove(&oldest) {
                self.bytes -= gone.size;
            }
        }
        true
    }

    /// A 304 or a refresh that changed nothing: the entry is as old as `now_ms` again (FRG-107).
    pub fn renew(&mut self, key: &str, now_ms: u64) {
        if let Some((entry, _)) = self.map.get_mut(key) {
            Arc::make_mut(entry).fetched_ms = now_ms;
        }
    }

    /// A refresh that failed: the entry stays and is stale again in `retry_in_ms`, so a forge that is down is not asked at every request.
    pub fn defer(&mut self, key: &str, now_ms: u64, retry_in_ms: u64) {
        if let Some((entry, _)) = self.map.get_mut(key) {
            let e = Arc::make_mut(entry);
            e.fetched_ms = (now_ms + retry_in_ms).saturating_sub(e.ttl_ms);
        }
    }

    pub fn remove(&mut self, key: &str) {
        if let Some((gone, tick)) = self.map.remove(key) {
            self.bytes -= gone.size;
            self.order.remove(&tick);
        }
    }

    /// Drops every entry whose key starts with `prefix`; how many went.
    pub fn drop_prefix(&mut self, prefix: &str) -> usize {
        self.dropped(prefix);
        let gone: Vec<String> = self.map.keys().filter(|k| k.starts_with(prefix)).cloned().collect();
        gone.iter().for_each(|k| self.remove(k));
        gone.len()
    }

    /// Drops an item and everything of it (its comments, its statuses), not another item whose number starts the same (FRG-104).
    pub fn drop_item(&mut self, item_key: &str) -> usize {
        self.dropped(item_key);
        let gone: Vec<String> = self.map.keys().filter(|k| k.as_str() == item_key || k.strip_prefix(item_key).is_some_and(|rest| rest.starts_with(['/', '?']))).cloned().collect();
        gone.iter().for_each(|k| self.remove(k));
        gone.len()
    }

    /// Drops everything of one account (FRG-010).
    pub fn drop_account(&mut self, account: &str) -> usize {
        self.drop_prefix(&format!("{account}/"))
    }
}

#[cfg(test)]
#[path = "cache_tests.rs"]
mod tests;
