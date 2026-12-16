//! The search and list index the host keeps for one extension (EXT-021, ADR-0056 decision 5). It is written from the
//! extension's `changes` (upserts, deletes, a reset, the ordered list edits of a timeline, the token of the last
//! batch), so lists, search and notifications work offline and while the helper is stopped. The extension's own store
//! stays the authority; this is a copy of what lists and search need (the envelopes), which can always be rebuilt by a
//! sync from no token.
//!
//! An extension's `remote_search` is not part of the index: the caller asks the extension and shows those hits next
//! to [`Index::search`]'s.

#[cfg(test)]
use crate::extension::check::Incoming;
use serde::{Deserialize, Serialize};
use shale_source_protocol::{Changes, Item, ListDiffKind};
use std::collections::{BTreeSet, HashMap};
use std::io;
use std::path::Path;

/// The most hits or rows one call gives back, whatever the caller asks for.
pub const MAX_RESULTS: usize = 1000;

/// An item's address: the account, the collection and the extension's own id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemRef {
    pub account: String,
    pub collection: String,
    pub id: String,
}

/// One result of [`Index::search`], best first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hit {
    pub item: ItemRef,
    pub score: u32,
}

#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
struct Collection {
    items: HashMap<String, Item>,
    /// The order of a timeline (the ids the list edits put there); items not in it come after, newest first.
    order: Vec<String>,
    /// the sync token of the last batch (the extension's cursor, not a credential)
    sync_token: Option<String>,
}

#[derive(Serialize, Deserialize)]
struct StoredCollection {
    account: String,
    collection: String,
    body: Collection,
}

#[derive(Serialize, Deserialize)]
struct Stored {
    version: u32,
    collections: Vec<StoredCollection>,
}

/// The index of one extension.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Index {
    collections: HashMap<(String, String), Collection>,
    /// The accounts that were taken out (FRG-010): a `changes` that is still on its way for one of them is ignored. Kept for this run only; a run that starts
    /// for an account readmits it ([`Index::readmit`]).
    gone: BTreeSet<String>,
}

fn moment(item: &Item) -> i64 {
    let t = &item.envelope.times;
    t.updated.or(t.created).or(t.start).unwrap_or(0)
}

impl Index {
    pub fn new() -> Index {
        Index::default()
    }

    /// Applies every `changes` batch among the checked notifications the host drained; returns how many batches.
    /// Built for tests only: the app applies a batch where it builds the notifications that follow it
    /// ([`notifications`](super::notify::notifications)).
    #[cfg(test)]
    pub fn absorb(&mut self, incoming: &[Incoming]) -> usize {
        let mut batches = 0;
        for i in incoming {
            if let Incoming::Changes(c) = i {
                self.apply(c);
                batches += 1;
            }
        }
        batches
    }

    /// Applies one batch (EXT-011): a reset first (it also forgets the token), then the upserts, the deletes, the
    /// ordered list edits in order, and the new token.
    pub fn apply(&mut self, c: &Changes) {
        if self.gone.contains(&c.account) {
            return;
        }
        let coll = self.collections.entry((c.account.clone(), c.collection.clone())).or_default();
        if c.reset {
            *coll = Collection::default();
        }
        for item in &c.upserts {
            coll.items.insert(item.id.clone(), item.clone());
        }
        for id in &c.deletes {
            coll.items.remove(id);
            coll.order.retain(|o| o != id);
        }
        for d in &c.list_diffs {
            match d.kind {
                ListDiffKind::Remove => coll.order.retain(|o| *o != d.id),
                ListDiffKind::Insert | ListDiffKind::Move => {
                    coll.order.retain(|o| *o != d.id);
                    let at = (d.index as usize).min(coll.order.len());
                    coll.order.insert(at, d.id.clone());
                }
                // a kind this version does not know changes nothing
                ListDiffKind::Other(_) => {}
            }
        }
        if let Some(t) = &c.new_token {
            coll.sync_token = Some(t.clone());
        }
    }

    /// The token of the last batch of a collection, to send with the next `sync`; none means a first sync. The scheduled run of an account asks for the collection
    /// `*` (EXT-310): an add-on that keeps its cursors there (the forge add-on) gets them back, and one that sends no such token gets none.
    pub fn token(&self, account: &str, collection: &str) -> Option<&str> {
        self.collections.get(&(account.to_string(), collection.to_string()))?.sync_token.as_deref()
    }

    /// An account was taken out (FRG-010): its items and its tokens leave the index, and a batch of it that arrives later is ignored. Whether the index held anything of it.
    pub fn forget(&mut self, account: &str) -> bool {
        let before = self.collections.len();
        self.collections.retain(|(a, _), _| a != account);
        let held = self.collections.len() != before;
        self.gone.insert(account.to_string());
        held
    }

    /// An account that runs again takes its batches again (a run starts for it, so it exists).
    pub fn readmit(&mut self, account: &str) {
        self.gone.remove(account);
    }

    /// Takes `account` out of the index file at `path`, when the add-on is not wired and nobody holds the index in memory: the file is read, the account's collections
    /// leave it and it is written again atomically. A file that is not there, or holds nothing of the account, is left alone. Whether the file changed.
    pub fn forget_in_file(path: &Path, account: &str) -> io::Result<bool> {
        let mut index = match Index::load(path) {
            Ok(index) => index,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
            Err(e) => return Err(e),
        };
        if !index.forget(account) {
            return Ok(false);
        }
        crate::fsutil::write_atomic(path, &index.to_bytes()?)?;
        Ok(true)
    }

    pub fn get(&self, account: &str, collection: &str, id: &str) -> Option<&Item> {
        self.collections.get(&(account.to_string(), collection.to_string()))?.items.get(id)
    }

    /// The item `id` of an account in whichever collection holds it, with that collection's id (a notification names
    /// the account and the item only). When two collections hold the id, the one that sorts first.
    pub fn find(&self, account: &str, id: &str) -> Option<(&str, &Item)> {
        self.collections.iter().filter(|((a, _), _)| a == account).filter_map(|((_, c), coll)| coll.items.get(id).map(|i| (c.as_str(), i))).min_by_key(|(c, _)| *c)
    }

    /// The `(account, collection)` of every collection, sorted. A reader that must not hold a lock for the whole index takes them first and then the items of one collection at a time
    /// ([`Index::items_of`]), so what waits for the lock waits for one collection and not for all of them (FRG-212).
    pub fn collection_keys(&self) -> Vec<(String, String)> {
        let mut keys: Vec<(String, String)> = self.collections.keys().cloned().collect();
        keys.sort();
        keys
    }

    /// The items of one collection, cloned (none for a collection that is not there), in no order.
    pub fn items_of(&self, account: &str, collection: &str) -> Vec<Item> {
        self.collections.get(&(account.to_string(), collection.to_string())).map(|c| c.items.values().cloned().collect()).unwrap_or_default()
    }

    /// How many items the index holds.
    pub fn len(&self) -> usize {
        self.collections.values().map(|c| c.items.len()).sum()
    }

    /// A page of a collection: the items of its timeline order first, then the others newest first (ties by id).
    /// Built for tests only until the family views draw a list (#1027).
    #[cfg(test)]
    pub fn list(&self, account: &str, collection: &str, offset: usize, limit: usize) -> Vec<&Item> {
        let Some(coll) = self.collections.get(&(account.to_string(), collection.to_string())) else { return Vec::new() };
        let mut rest: Vec<&Item> = coll.items.values().filter(|i| !coll.order.contains(&i.id)).collect();
        rest.sort_by(|a, b| moment(b).cmp(&moment(a)).then_with(|| a.id.cmp(&b.id)));
        let ordered = coll.order.iter().filter_map(|id| coll.items.get(id));
        ordered.chain(rest).skip(offset).take(limit.min(MAX_RESULTS)).collect()
    }

    /// The families of the items the index holds, by name: the host draws one view for each (EXT-017, EXT-090).
    pub fn families(&self) -> BTreeSet<String> {
        self.collections.values().flat_map(|c| c.items.values().map(|i| i.family.as_str().to_string())).collect()
    }

    /// The items of one family in every collection of every account, newest first (ties by account, collection and id), at
    /// most `limit` of them: what the view of a family lists (EXT-017).
    pub fn of_family(&self, family: &str, limit: usize) -> Vec<(ItemRef, &Item)> {
        let mut found: Vec<(ItemRef, &Item)> = Vec::new();
        for ((acc, coll), c) in &self.collections {
            for item in c.items.values().filter(|i| i.family.as_str() == family) {
                found.push((ItemRef { account: acc.clone(), collection: coll.clone(), id: item.id.clone() }, item));
            }
        }
        found.sort_by(|(a, ai), (b, bi)| moment(bi).cmp(&moment(ai)).then_with(|| (&a.account, &a.collection, &a.id).cmp(&(&b.account, &b.collection, &b.id))));
        found.truncate(limit.min(MAX_RESULTS));
        found
    }

    /// The items whose title, people, snippet or tags hold every word of `query` (any case); a word in the title
    /// counts three times. `account` limits it to one account. Best first, then newest, then by id.
    pub fn search(&self, account: Option<&str>, query: &str, limit: usize) -> Vec<Hit> {
        let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
        if words.is_empty() {
            return Vec::new();
        }
        let mut hits: Vec<(Hit, i64)> = Vec::new();
        for ((acc, coll), c) in &self.collections {
            if account.is_some_and(|a| a != acc) {
                continue;
            }
            for item in c.items.values() {
                let Some(score) = score(item, &words) else { continue };
                hits.push((Hit { item: ItemRef { account: acc.clone(), collection: coll.clone(), id: item.id.clone() }, score }, moment(item)));
            }
        }
        hits.sort_by(|(a, am), (b, bm)| b.score.cmp(&a.score).then(bm.cmp(am)).then_with(|| a.item.id.cmp(&b.item.id)).then_with(|| a.item.collection.cmp(&b.item.collection)));
        hits.into_iter().take(limit.min(MAX_RESULTS)).map(|(h, _)| h).collect()
    }

    /// The bytes of the index file: what [`Index::load`] reads back. The app writes them on a thread of its own, atomically, so the
    /// index is there the next time Shale starts, with the extension stopped (EXT-021).
    pub fn to_bytes(&self) -> io::Result<Vec<u8>> {
        let mut collections: Vec<StoredCollection> = self.collections.iter().map(|((a, c), body)| StoredCollection { account: a.clone(), collection: c.clone(), body: body.clone() }).collect();
        collections.sort_by(|a, b| (&a.account, &a.collection).cmp(&(&b.account, &b.collection)));
        serde_json::to_vec(&Stored { version: 1, collections }).map_err(io::Error::other)
    }

    /// Writes the index to `path` (atomically).
    /// Built for tests only: the app writes [`Index::to_bytes`] on its writer thread.
    #[cfg(test)]
    pub fn save(&self, path: &Path) -> io::Result<()> {
        crate::fsutil::write_atomic(path, &self.to_bytes()?)
    }

    /// Reads an index written by [`Index::save`]; no file is an empty index (a first start), a file that is not an
    /// index is an error (the caller starts empty and syncs again, which rebuilds it).
    pub fn load(path: &Path) -> io::Result<Index> {
        let bytes = match crate::fsutil::read(path) {
            Ok(b) => b,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Index::new()),
            Err(e) => return Err(e),
        };
        let stored: Stored = serde_json::from_slice(&bytes).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        if stored.version != 1 {
            return Err(io::Error::new(io::ErrorKind::InvalidData, format!("an index of version {}", stored.version)));
        }
        Ok(Index { collections: stored.collections.into_iter().map(|c| ((c.account, c.collection), c.body)).collect(), ..Index::default() })
    }
}

/// How well `item` matches: none unless every word is somewhere, the title weighing three.
fn score(item: &Item, words: &[String]) -> Option<u32> {
    let e = &item.envelope;
    let title = e.title.to_lowercase();
    let people: String = e.authors.iter().chain(&e.participants).flat_map(|p| [p.name.as_deref(), p.address.as_deref()]).flatten().collect::<Vec<_>>().join(" ").to_lowercase();
    let rest = format!("{} {} {}", e.snippet, e.tags.join(" "), people).to_lowercase();
    let mut total = 0;
    for w in words {
        let in_title = title.contains(w.as_str());
        if !in_title && !rest.contains(w.as_str()) {
            return None;
        }
        total += if in_title { 3 } else { 1 };
    }
    Some(total)
}

#[cfg(test)]
mod tests {
    use super::*;
    use shale_source_protocol::testing::{FakeHost, FakeSource};
    use shale_source_protocol::transport::in_process;
    use shale_source_protocol::{methods, Envelope, Family, Hello, ListDiff, Person, ProtocolVersion, SyncParams, Times};

    fn item(id: &str, title: &str, updated: i64) -> Item {
        Item {
            id: id.into(),
            collection: "inbox".into(),
            family: Family::Ticket,
            envelope: Envelope { title: title.into(), times: Times { updated: Some(updated), ..Times::default() }, ..Envelope::default() },
            body: None,
            attachments: vec![],
            payload: None,
        }
    }

    fn batch(upserts: Vec<Item>, token: &str) -> Changes {
        Changes { account: "a".into(), collection: "inbox".into(), upserts, new_token: Some(token.into()), ..Changes::default() }
    }

    fn ids(items: Vec<&Item>) -> Vec<String> {
        items.into_iter().map(|i| i.id.clone()).collect()
    }

    // spec: EXT-021
    #[test]
    fn ext_021_a_batch_upserts_deletes_resets_and_keeps_the_token() {
        let mut ix = Index::new();
        assert_eq!(ix.token("a", "inbox"), None);
        ix.apply(&batch(vec![item("1", "One", 1), item("2", "Two", 2)], "t1"));
        ix.apply(&Changes { account: "a".into(), collection: "inbox".into(), upserts: vec![item("2", "Two again", 5)], deletes: vec!["1".into()], new_token: Some("t2".into()), ..Changes::default() });
        assert_eq!(ix.len(), 1);
        assert_eq!(ix.get("a", "inbox", "2").unwrap().envelope.title, "Two again");
        assert_eq!(ix.token("a", "inbox"), Some("t2"));
        // a batch with no token leaves the token; a reset forgets everything, the token too
        ix.apply(&Changes { account: "a".into(), collection: "inbox".into(), upserts: vec![item("3", "Three", 3)], ..Changes::default() });
        assert_eq!(ix.token("a", "inbox"), Some("t2"));
        ix.apply(&Changes { account: "a".into(), collection: "inbox".into(), reset: true, upserts: vec![item("9", "Nine", 9)], ..Changes::default() });
        assert_eq!((ix.len(), ix.token("a", "inbox")), (1, None));
        assert!(ix.get("a", "other", "9").is_none() && ix.get("b", "inbox", "9").is_none());
        assert_eq!(ix.find("a", "9").map(|(c, i)| (c, i.id.as_str())), Some(("inbox", "9")));
        assert!(ix.find("b", "9").is_none() && ix.find("a", "8").is_none());
    }

    // spec: EXT-021
    #[test]
    fn ext_021_a_list_is_the_timeline_order_then_the_newest_first_and_pages() {
        let mut ix = Index::new();
        let diff = |kind, id: &str, index| ListDiff { kind, id: id.into(), index };
        ix.apply(&Changes {
            account: "a".into(),
            collection: "inbox".into(),
            upserts: vec![item("1", "a", 10), item("2", "b", 20), item("3", "c", 30), item("4", "d", 5)],
            list_diffs: vec![diff(ListDiffKind::Insert, "1", 0), diff(ListDiffKind::Insert, "2", 0), diff(ListDiffKind::Insert, "9", 99), diff(ListDiffKind::Other("x".into()), "3", 0)],
            ..Changes::default()
        });
        // the order is 2, 1, 9 (9 has no item); then the rest newest first: 3, 4
        assert_eq!(ids(ix.list("a", "inbox", 0, 10)), ["2", "1", "3", "4"]);
        assert_eq!(ids(ix.list("a", "inbox", 1, 2)), ["1", "3"]);
        ix.apply(&Changes { account: "a".into(), collection: "inbox".into(), list_diffs: vec![diff(ListDiffKind::Move, "1", 0), diff(ListDiffKind::Remove, "2", 0)], ..Changes::default() });
        assert_eq!(ids(ix.list("a", "inbox", 0, 10)), ["1", "3", "2", "4"]);
        assert!(ix.list("a", "nothing", 0, 10).is_empty());
        assert_eq!(ix.list("a", "inbox", 0, usize::MAX).len(), 4, "a huge limit is capped, not an overflow");
    }

    // spec: EXT-021
    #[test]
    fn ext_021_search_needs_every_word_weighs_the_title_and_limits_to_an_account() {
        let mut ix = Index::new();
        let mut mail = item("1", "Invoice March", 1);
        mail.envelope.snippet = "please pay".into();
        mail.envelope.authors = vec![Person { name: Some("Ann".into()), address: Some("ann@example.org".into()) }];
        mail.envelope.tags = vec!["billing".into()];
        let mut other = item("2", "Lunch", 9);
        other.envelope.snippet = "invoice for lunch, march".into();
        ix.apply(&batch(vec![mail, other], "t"));
        ix.apply(&Changes { account: "b".into(), collection: "q".into(), upserts: vec![item("3", "Invoice", 100)], ..Changes::default() });
        let hits = ix.search(None, "INVOICE march", 10);
        let order: Vec<&str> = hits.iter().map(|h| h.item.id.as_str()).collect();
        assert_eq!(order, ["1", "2"], "the title match ranks first, and a word that is nowhere drops an item: {hits:?}");
        assert_eq!(hits[0].score, 6);
        assert_eq!(ix.search(Some("b"), "invoice", 10).len(), 1);
        assert_eq!(ix.search(None, "ann@example", 10).len(), 1, "people count");
        assert_eq!(ix.search(None, "billing", 10)[0].item.id, "1", "tags count");
        assert!(ix.search(None, "   ", 10).is_empty() && ix.search(None, "zzz", 10).is_empty());
        assert_eq!(ix.search(None, "invoice", 1).len(), 1);
    }

    // spec: EXT-021
    #[test]
    fn ext_021_the_index_survives_a_restart_and_a_bad_file_is_an_error() {
        let dir = test_dir::TestDir::new("ext-index");
        let path = dir.join("index.json");
        assert_eq!(Index::load(&path).unwrap(), Index::new(), "no file is an empty index");
        let mut ix = Index::new();
        ix.apply(&batch(vec![item("1", "One", 1)], "t1"));
        ix.save(&path).unwrap();
        let back = Index::load(&path).unwrap();
        assert_eq!(back, ix);
        assert_eq!(back.token("a", "inbox"), Some("t1"));
        std::fs::write(&path, b"not json").unwrap();
        assert!(Index::load(&path).is_err());
        std::fs::write(&path, br#"{"version": 2, "collections": []}"#).unwrap();
        assert!(Index::load(&path).unwrap_err().to_string().contains("version 2"));
    }

    // spec: FRG-010
    #[test]
    fn frg_010_an_account_that_is_taken_out_loses_its_items_and_its_token_and_a_late_batch_of_it_is_ignored() {
        let mut ix = Index::new();
        ix.apply(&batch(vec![item("1", "One", 1)], "t1"));
        ix.apply(&Changes { account: "a".into(), collection: "*".into(), new_token: Some("cursors".into()), ..Changes::default() });
        ix.apply(&Changes { account: "b".into(), collection: "inbox".into(), upserts: vec![item("9", "Other account", 9)], new_token: Some("tb".into()), ..Changes::default() });
        assert_eq!(ix.token("a", "*"), Some("cursors"), "the token of `*` is the cursor of an add-on that keeps it here (EXT-310)");
        assert!(ix.forget("a"), "it held something");
        assert_eq!((ix.len(), ix.token("a", "*"), ix.token("a", "inbox"), ix.token("b", "inbox")), (1, None, None, Some("tb")), "only the other account is left");
        assert!(!ix.forget("a"), "nothing more to forget");
        ix.apply(&batch(vec![item("2", "Late", 2)], "late"));
        ix.apply(&Changes { account: "a".into(), collection: "*".into(), new_token: Some("late".into()), ..Changes::default() });
        assert_eq!((ix.len(), ix.token("a", "*")), (1, None), "a batch that was on its way is ignored, token included");
        ix.apply(&Changes { account: "b".into(), collection: "inbox".into(), upserts: vec![item("8", "Still taken", 8)], ..Changes::default() });
        assert_eq!(ix.len(), 2, "the other account goes on");
        ix.readmit("a");
        ix.apply(&batch(vec![item("3", "Again", 3)], "t3"));
        assert_eq!(ix.token("a", "inbox"), Some("t3"));
    }

    // spec: FRG-010
    #[test]
    fn frg_010_an_account_is_taken_out_of_the_index_file_when_nothing_holds_the_index() {
        let dir = test_dir::TestDir::new("ext-index-forget");
        let path = dir.join("index.json");
        assert!(!Index::forget_in_file(&path, "a").unwrap(), "no file, nothing to do");
        let mut ix = Index::new();
        ix.apply(&batch(vec![item("1", "One", 1)], "t1"));
        ix.apply(&Changes { account: "b".into(), collection: "inbox".into(), upserts: vec![item("9", "Kept", 9)], ..Changes::default() });
        ix.save(&path).unwrap();
        assert!(!Index::forget_in_file(&path, "nobody").unwrap(), "an account the file does not hold leaves it alone");
        assert!(Index::forget_in_file(&path, "a").unwrap());
        let back = Index::load(&path).unwrap();
        assert_eq!((back.len(), back.token("a", "inbox"), back.get("b", "inbox", "9").is_some()), (1, None, true));
        std::fs::write(&path, b"not json").unwrap();
        assert!(Index::forget_in_file(&path, "a").is_err(), "a file that is no index is not touched");
        assert_eq!(std::fs::read(&path).unwrap(), b"not json");
    }

    fn sync<R: std::io::Read, W: std::io::Write>(host: &mut FakeHost<R, W>, ix: &mut Index) -> usize {
        host.received.clear();
        let params = SyncParams { account: "a".into(), collection: "inbox".into(), token: ix.token("a", "inbox").map(str::to_string), ..SyncParams::default() };
        host.call(methods::SYNC, params).unwrap();
        let incoming: Vec<Incoming> = host.changes().into_iter().map(Incoming::Changes).collect();
        ix.absorb(&incoming)
    }

    // spec: EXT-021
    #[test]
    fn ext_021_the_index_is_fed_from_a_sync_against_the_fake_source_and_the_token_makes_the_next_one_incremental() {
        let (host_end, mut source_end) = in_process();
        let canned = vec![batch(vec![item("1", "One", 1), item("2", "Two", 2)], "t1"), batch(vec![item("3", "Three", 3)], "t2")];
        let thread = std::thread::spawn(move || FakeSource::new(Hello::new(vec![ProtocolVersion::CURRENT], &[]), canned).serve(&mut source_end).unwrap());
        let mut host = FakeHost::new(host_end);
        let mut ix = Index::new();
        assert_eq!(sync(&mut host, &mut ix), 2, "a first sync sends both batches");
        assert_eq!((ix.len(), ix.token("a", "inbox")), (3, Some("t2")));
        assert_eq!(sync(&mut host, &mut ix), 0, "with the last token nothing is sent");
        assert_eq!(ix.search(None, "three", 5).len(), 1);
        assert_eq!(ix.absorb(&[Incoming::Notify(shale_source_protocol::Notify { account: "a".into(), item: "1".into(), urgency: shale_source_protocol::Urgency::Low, group: None })]), 0, "only changes feed the index");
        drop(host);
        thread.join().unwrap();
    }

    // spec: EXT-017, EXT-090
    #[test]
    fn ext_017_the_families_of_the_index_and_the_items_of_one_family_newest_first() {
        let mut idx = Index::new();
        let other = Item { family: Family::Other("hologram".into()), ..item("h", "Odd", 3) };
        let post = Item { collection: "feed".into(), family: Family::Post, ..item("p", "A post", 50) };
        idx.apply(&Changes { account: "a".into(), collection: "inbox".into(), upserts: vec![item("t1", "Old", 1), item("t2", "New", 9), other], ..Changes::default() });
        idx.apply(&Changes { account: "b".into(), collection: "feed".into(), upserts: vec![post, item("t3", "Newest", 20)], ..Changes::default() });
        assert_eq!(idx.families().into_iter().collect::<Vec<_>>(), ["hologram", "post", "ticket"]);
        let ids = |family: &str, limit: usize| idx.of_family(family, limit).into_iter().map(|(r, _)| format!("{}/{}/{}", r.account, r.collection, r.id)).collect::<Vec<_>>();
        assert_eq!(ids("ticket", 10), ["b/feed/t3", "a/inbox/t2", "a/inbox/t1"], "across accounts and collections, newest first");
        assert_eq!(ids("ticket", 2), ["b/feed/t3", "a/inbox/t2"], "limited");
        assert_eq!(ids("hologram", 10), ["a/inbox/h"]);
        assert!(ids("document", 10).is_empty());
        assert!(Index::new().families().is_empty());
    }
}
