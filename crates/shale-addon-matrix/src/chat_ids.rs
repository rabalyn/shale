//! The IDs of the messages Shale gave to the send queue (EXT-340, #1545).
//!
//! Shale makes a random ID for each message, reply, thread message, edit and file (`ChatCommandParams::send_id`). **The order of the writes** in the add-on is: the SDK
//! stores the request (the `Timeline` call returned `Ok`), then [`IdBook::record`] writes the ID into the account's own store, then `queued` is told with the ID. After a stop
//! of the add-on Shale asks (`chat/stored`) which of its open IDs are stored: an ID that is there means the same as `queued`; one that is not there was not stored, or the add-on
//! stopped between the SDK's write and its own. The ID is **never** part of the event's content and never goes to a server: it lives in the key-value table of the account's
//! state store (`get_custom_value`), which cannot be listed, so one value holds a bounded list (the oldest dropped), read and written under one lock per account.
//!
//! The list logic ([`IdList`]) and the order of the steps ([`IdBook::stored_then`]) work on the small trait [`Kv`], so they are tested without a server.

use shale_source_protocol::check_send_id;
use std::future::Future;
use std::sync::Arc;

/// The key of the one value in the store.
pub(crate) const KEY: &[u8] = b"shale.send-ids.1";
/// The most IDs the list keeps; the oldest are dropped.
pub(crate) const KEPT: usize = 1000;
/// The most bytes of the stored value that are read: a bigger one is damaged, counts as empty and is written over.
const MAX_BYTES: usize = 1 << 20;

/// The key-value table of the account's store, as far as the IDs need it.
pub(crate) trait Kv: Send + Sync {
    fn get(&self, key: &[u8]) -> impl Future<Output = Result<Option<Vec<u8>>, String>> + Send;
    fn set(&self, key: &[u8], value: Vec<u8>) -> impl Future<Output = Result<(), String>> + Send;
}

impl Kv for matrix_sdk::DynStateStore {
    async fn get(&self, key: &[u8]) -> Result<Option<Vec<u8>>, String> {
        matrix_sdk::StateStore::get_custom_value(self, key).await.map_err(|e| e.to_string())
    }

    async fn set(&self, key: &[u8], value: Vec<u8>) -> Result<(), String> {
        matrix_sdk::StateStore::set_custom_value(self, key, value).await.map(|_| ()).map_err(|e| e.to_string())
    }
}

/// One ID that was written down, and when (milliseconds since the Unix epoch, from the clock of the book). The time stays on this computer: it is not in an event and not on the
/// wire. A record whose time cannot be read is kept, its time is unknown.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Record {
    pub id: String,
    pub at: Option<i64>,
}

/// The list of IDs as stored: `{"ids": [{"id": "...", "at": 1}]}`, oldest first.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct IdList(pub Vec<Record>);

impl IdList {
    /// Reads a stored value. Anything damaged (not JSON, not the shape, too big) is an empty list, and a record whose ID is not well formed is dropped (nothing could ask for
    /// it); a record with an unreadable time is kept with an unknown time. Never fails.
    pub(crate) fn parse(bytes: &[u8]) -> IdList {
        if bytes.len() > MAX_BYTES {
            return IdList::default();
        }
        let Ok(value) = serde_json::from_slice::<serde_json::Value>(bytes) else { return IdList::default() };
        let Some(items) = value.get("ids").and_then(|i| i.as_array()) else { return IdList::default() };
        let mut list: Vec<Record> = items
            .iter()
            .filter_map(|item| {
                let id = item.get("id")?.as_str()?;
                check_send_id("send_id", id).ok()?;
                Some(Record { id: id.to_string(), at: item.get("at").and_then(|a| a.as_i64()) })
            })
            .collect();
        let over = list.len().saturating_sub(KEPT);
        list.drain(..over);
        IdList(list)
    }

    pub(crate) fn to_bytes(&self) -> Vec<u8> {
        let ids: Vec<serde_json::Value> = self.0.iter().map(|r| serde_json::json!({"id": r.id, "at": r.at})).collect();
        serde_json::to_vec(&serde_json::json!({ "ids": ids })).unwrap_or_default()
    }

    /// Writes an ID down (once) as the newest; more than [`KEPT`] drops the oldest.
    pub(crate) fn push(&mut self, id: &str, now_ms: i64) {
        self.0.retain(|r| r.id != id);
        self.0.push(Record { id: id.to_string(), at: Some(now_ms) });
        let over = self.0.len().saturating_sub(KEPT);
        self.0.drain(..over);
    }

    pub(crate) fn contains(&self, id: &str) -> bool {
        self.0.iter().any(|r| r.id == id)
    }

    /// Takes these IDs out; whether any was there.
    pub(crate) fn remove(&mut self, ids: &[String]) -> bool {
        let before = self.0.len();
        self.0.retain(|r| !ids.contains(&r.id));
        self.0.len() < before
    }
}

/// The milliseconds since the Unix epoch now; the clock of a book that a test sets is another function.
fn system_now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

/// The IDs of one account: **one lock** for every read and write of its list, and the clock that dates a record.
pub(crate) struct IdBook {
    lock: tokio::sync::Mutex<()>,
    now: Arc<dyn Fn() -> i64 + Send + Sync>,
}

impl IdBook {
    pub(crate) fn new() -> IdBook {
        IdBook::with_clock(Arc::new(system_now))
    }

    /// A book whose clock a test sets.
    pub(crate) fn with_clock(now: Arc<dyn Fn() -> i64 + Send + Sync>) -> IdBook {
        IdBook { lock: tokio::sync::Mutex::new(()), now }
    }

    /// The list as it is stored: damaged is empty; a store that cannot be read is an error (nothing may be written over what could not be read).
    async fn read<K: Kv + ?Sized>(kv: &K) -> Result<IdList, String> {
        Ok(kv.get(KEY).await?.map_or_else(IdList::default, |b| IdList::parse(&b)))
    }

    /// Writes the ID down: read, push, write, all under the lock. An error is told to the caller, which never lets it stop `queued`.
    pub(crate) async fn record<K: Kv + ?Sized>(&self, kv: &K, id: &str) -> Result<(), String> {
        let _held = self.lock.lock().await;
        let mut list = Self::read(kv).await?;
        list.push(id, (self.now)());
        kv.set(KEY, list.to_bytes()).await
    }

    /// Which of `ask` are stored. A store that cannot be read knows nothing: the answer is empty, which is the cautious one (the host then says "may have been sent").
    pub(crate) async fn known<K: Kv + ?Sized>(&self, kv: &K, ask: &[String]) -> Vec<String> {
        let _held = self.lock.lock().await;
        match Self::read(kv).await {
            Ok(list) => ask.iter().filter(|i| list.contains(i)).cloned().collect(),
            Err(_) => Vec::new(),
        }
    }

    /// Drops these IDs, which the host has settled. A failure is ignored: the list is bounded anyway.
    pub(crate) async fn forget<K: Kv + ?Sized>(&self, kv: &K, ids: &[String]) {
        if ids.is_empty() {
            return;
        }
        let _held = self.lock.lock().await;
        if let Ok(mut list) = Self::read(kv).await {
            if list.remove(ids) {
                let _ = kv.set(KEY, list.to_bytes()).await;
            }
        }
    }

    /// The answer of `chat/stored`: the question first, then the forgetting (an ID that is asked and forgotten in one request is still answered).
    pub(crate) async fn answer<K: Kv + ?Sized>(&self, kv: &K, ask: &[String], forget: &[String]) -> Vec<String> {
        let stored = self.known(kv, ask).await;
        self.forget(kv, forget).await;
        stored
    }

    /// The order of the steps for one message: `send` is the call that makes the SDK store the request; only when it returned `Ok` is the ID written down; the result of `send`
    /// is the result, whatever the write did (a write that fails never keeps `queued` back, and an error of `send` writes nothing).
    pub(crate) async fn stored_then<K: Kv + ?Sized, T>(&self, kv: &K, id: Option<&str>, send: impl Future<Output = Result<T, String>>) -> Result<T, String> {
        let sent = send.await?;
        if let Some(id) = id {
            let _ = self.record(kv, id).await;
        }
        Ok(sent)
    }
}

#[cfg(test)]
#[path = "chat_ids_tests.rs"]
mod tests;
