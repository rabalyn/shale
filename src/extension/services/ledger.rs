//! The ledger of accepted proposals (EXT-289, #1390): the notes an add-on proposed that the host accepted (`vault/propose` was answered
//! `queued` or `waiting`) and has not written into the vault yet. The add-on moves its sync point when its run ends, but the write comes
//! later and may be refused, held for a grant, or lost when Shale ends first: without a record the next run would not offer the item
//! again, and the note would be missing for good. This file is that record.
//!
//! * One file per vault and add-on on this computer, below the vault's **device-local** folder (`device_local::local_dir`), a line of
//!   JSON per change: the account, the family and the id of a proposal, **never its text**. A line `add` is on disk (synced) before
//!   `vault/propose` is answered; a line `drop` follows when the note was written, found unchanged or frozen. A refused proposal (also one
//!   refused because the vault was closed or the file kept changing) is not dropped.
//! * Lines are appended, never a rewrite per proposal: a batch of a thousand proposals costs a thousand short appends. The file is
//!   rewritten from what is held (compacted) when the writer is idle and the file holds mostly dead lines, and at the start when its last
//!   line was torn by a stop in the middle of an append (that proposal was never answered: the add-on does not know it as accepted).
//! * A ledger that does not read as one is **damaged**: it is kept beside itself as `<name>.broken-<date>` (`fsutil::set_aside`), the
//!   person is told, and a new one is begun. A ledger that cannot be read at all is **left alone** and never overwritten; until it can be
//!   read every proposal is refused with words, so nothing is accepted that could not be recorded.
//! * At the next run the entries of the account are named to the add-on (`SyncParams::pending`, feature `sync-pending`). After a run
//!   that ended cleanly the named entries that the add-on did not propose again (the item is gone) are dropped; after any other run they stay.

use serde::{Deserialize, Serialize};
use shale_source_protocol::validate::MAX_ENTRIES;
use shale_source_protocol::{PendingProposal, VaultPropose};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

/// The file is rewritten (compacted) when it holds more lines than twice its entries plus this many.
const SLACK_LINES: usize = 64;

/// One proposal of the ledger: the account, the family (empty: the add-on's main family) and the id. Never a text.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Key {
    pub account: String,
    pub family: String,
    pub id: String,
}

impl Key {
    /// The key of a proposal as the add-on made it.
    pub fn of(p: &VaultPropose) -> Key {
        Key { account: p.account.clone(), family: p.family.clone().unwrap_or_default(), id: p.id.clone() }
    }

    /// How an entry is named to the add-on.
    fn named(&self) -> PendingProposal {
        PendingProposal { family: Some(self.family.clone()).filter(|f| !f.is_empty()), id: self.id.clone() }
    }
}

/// A line of the file.
#[derive(Serialize, Deserialize)]
struct Line {
    /// `true`: the proposal was accepted; `false`: it was written (or its item is gone) and is dropped.
    add: bool,
    #[serde(rename = "a")]
    account: String,
    #[serde(rename = "f", default, skip_serializing_if = "String::is_empty")]
    family: String,
    #[serde(rename = "i")]
    id: String,
}

impl Line {
    fn of(key: &Key, add: bool) -> Line {
        Line { add, account: key.account.clone(), family: key.family.clone(), id: key.id.clone() }
    }

    fn text(&self) -> String {
        let mut text = serde_json::to_string(self).unwrap_or_default();
        text.push('\n');
        text
    }
}

enum Health {
    Ready,
    /// The ledger cannot be used: why, in words. Every proposal is refused with it.
    Unusable(String),
}

struct Inner {
    path: PathBuf,
    health: Health,
    /// What the file holds: the proposals accepted and not written (or not yet known to be gone).
    entries: BTreeSet<Key>,
    /// How many proposals of a key wait in the queue or are being written in this session (the parts of one note are several proposals).
    inflight: HashMap<Key, u32>,
    /// A proposal of the key was refused since the last run of its account began: the entry stays whatever else is written.
    failed: HashSet<Key>,
    /// The keys proposed in this session since the last run of their account began.
    seen: HashSet<Key>,
    /// What each account's run was told to propose again.
    named: HashMap<String, Vec<Key>>,
    /// The file opened for appending; none until the first line, and again after a rewrite or a failed append.
    file: Option<File>,
    /// The lines the file holds.
    lines: usize,
    /// The file must be rewritten from `entries` before the next append (its last line is torn, or an append failed).
    rewrite: bool,
    /// What the person is told, once.
    notices: Vec<String>,
    /// The ledger was given up (EXT-410): another vault or another addons folder was bound, and a new ledger of the same file may exist.
    closed: bool,
}

/// The ledger of one add-on in one vault.
pub struct Ledger {
    inner: Mutex<Inner>,
}

fn lock(m: &Mutex<Inner>) -> MutexGuard<'_, Inner> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn words(path: &Path, what: &str) -> String {
    format!("the ledger of accepted notes {} {what}", path.display())
}

/// What a file's text holds: the entries and how many lines it has, or why it is damaged. A last line that is torn (it has no end of line and
/// does not parse) was never answered to the add-on and is left out (`torn`).
struct Parsed {
    entries: BTreeSet<Key>,
    lines: usize,
    torn: bool,
}

fn parse(bytes: &[u8]) -> Result<Parsed, String> {
    let text = std::str::from_utf8(bytes).map_err(|e| format!("it is not text ({e})"))?;
    let ends_clean = text.is_empty() || text.ends_with('\n');
    let mut entries = BTreeSet::new();
    let (mut lines, mut torn) = (0, false);
    let all: Vec<&str> = text.split('\n').collect();
    for (n, raw) in all.iter().enumerate() {
        let last = n + 1 == all.len();
        // (what follows the last end of line is an empty piece, or the line that was being written)
        if raw.is_empty() {
            continue;
        }
        match serde_json::from_str::<Line>(raw) {
            Ok(l) => {
                let key = Key { account: l.account, family: l.family, id: l.id };
                if l.add {
                    entries.insert(key);
                } else {
                    entries.remove(&key);
                }
                lines += 1;
                torn |= last && !ends_clean;
            }
            Err(_) if last && !ends_clean => torn = true,
            Err(e) => return Err(format!("line {} does not read ({e})", n + 1)),
        }
    }
    Ok(Parsed { entries, lines, torn })
}

impl Ledger {
    fn make(path: &Path, health: Health, parsed: Option<Parsed>, notices: Vec<String>) -> Ledger {
        let (entries, lines, rewrite) = parsed.map_or((BTreeSet::new(), 0, false), |p| (p.entries, p.lines, p.torn));
        Ledger { inner: Mutex::new(Inner { path: path.to_path_buf(), health, entries, inflight: HashMap::new(), failed: HashSet::new(), seen: HashSet::new(), named: HashMap::new(), file: None, lines, rewrite, notices, closed: false }) }
    }

    /// The ledger at `path` (a file of the device-local folder of the vault, which the caller has checked for links). It never fails: a file that
    /// is not there is an empty ledger, a damaged one is set aside and said, and one that cannot be read is left alone and makes every
    /// [`Ledger::accept`] refuse with words.
    pub fn open(path: &Path) -> Ledger {
        let bytes = match crate::fsutil::read(path) {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ledger::make(path, Health::Ready, None, Vec::new()),
            Err(e) => {
                let why = words(path, &format!("cannot be read ({e}): it is left as it is, and no note of this add-on is taken until it can be read"));
                tracing::warn!("{why}");
                return Ledger::make(path, Health::Unusable(why.clone()), None, vec![why]);
            }
        };
        match parse(&bytes) {
            Ok(parsed) => Ledger::make(path, Health::Ready, Some(parsed), Vec::new()),
            Err(problem) => match crate::fsutil::set_aside(path) {
                Ok(kept) => {
                    let said = words(path, &format!("was damaged ({problem}). It is kept as {}. Notes that this add-on had proposed and the vault had not written yet may be missing from it: Sync now fetches what changed, and a full sync brings back what is missing.", kept.display()));
                    tracing::warn!("{said}");
                    Ledger::make(path, Health::Ready, None, vec![said])
                }
                Err(e) => {
                    let why = words(path, &format!("is damaged ({problem}) and could not be set aside ({e}): it is left as it is, and no note of this add-on is taken until it is restored or moved away"));
                    tracing::warn!("{why}");
                    Ledger::make(path, Health::Unusable(why.clone()), None, vec![why])
                }
            },
        }
    }

    /// A ledger that cannot be used for `why` (the folder of the file could not be checked): every proposal is refused with it.
    pub fn unusable(path: &Path, why: &str) -> Ledger {
        let why = words(path, &format!("cannot be used ({why}): no note of this add-on is taken until it can"));
        tracing::warn!("{why}");
        Ledger::make(path, Health::Unusable(why.clone()), None, vec![why])
    }

    /// The ledger is given up for good (EXT-410): the services of its vault were bound to another vault or addons folder, which opens a ledger of the same file
    /// again, so this one never writes the file again: it accepts nothing more, a rewrite from here would lose what the new one added, and a line that drops an
    /// entry could drop the one a newer proposal of the same item counts on (the new ledger holds the entry already and appends nothing for it). So the entry of
    /// the note that the old writer is still writing stays, and the item is proposed once more.
    pub fn close(&self) {
        lock(&self.inner).closed = true;
    }

    /// What the person is to be told about the ledger (a damaged one that was set aside, one that cannot be read), once.
    pub fn take_notices(&self) -> Vec<String> {
        std::mem::take(&mut lock(&self.inner).notices)
    }

    /// The proposals that are in the ledger (for the tests and the status).
    #[cfg(test)]
    pub fn entries(&self) -> Vec<Key> {
        lock(&self.inner).entries.iter().cloned().collect()
    }

    /// The lines the file holds (a test of the compaction).
    #[cfg(test)]
    pub fn lines(&self) -> usize {
        lock(&self.inner).lines
    }

    /// Records that the proposal `key` was accepted: the entry is on disk when this returns, which is before `vault/propose` is answered. An
    /// error says in words why it could not be saved; the proposal is then refused and nothing was recorded.
    pub fn accept(&self, key: &Key) -> Result<(), String> {
        let mut g = lock(&self.inner);
        if let Health::Unusable(why) = &g.health {
            return Err(why.clone());
        }
        if g.closed {
            return Err(words(&g.path, "was given up because another vault was opened: the note was not taken, the add-on proposes it again at its next run"));
        }
        if !g.entries.contains(key) {
            if let Err(e) = append(&mut g, key, true) {
                return Err(words(&g.path, &format!("could not be written ({e}): the note was not taken, the add-on proposes it again at its next run")));
            }
            g.entries.insert(key.clone());
        }
        *g.inflight.entry(key.clone()).or_insert(0) += 1;
        g.seen.insert(key.clone());
        Ok(())
    }

    /// One proposal of `key` is over: `written` when its note was written, found unchanged or frozen; not written when it was refused. The entry
    /// goes when no proposal of the key waits any more and none of them was refused.
    pub fn settle(&self, key: &Key, written: bool) {
        let mut g = lock(&self.inner);
        if let Some(n) = g.inflight.get_mut(key) {
            *n = n.saturating_sub(1);
            if *n == 0 {
                g.inflight.remove(key);
            }
        }
        if !written {
            g.failed.insert(key.clone());
        }
        if g.inflight.contains_key(key) || g.failed.contains(key) {
            return;
        }
        drop_entry(&mut g, key);
    }

    /// A run of `account` begins: the entries to name to the add-on (those that no proposal of this session waits for, at most
    /// [`MAX_ENTRIES`]), remembered as what this run was told to propose again. The run must not begin while another run of the account is going.
    pub fn begin_run(&self, account: &str) -> Vec<PendingProposal> {
        let mut g = lock(&self.inner);
        g.seen.retain(|k| k.account != account);
        g.named.remove(account);
        if matches!(g.health, Health::Unusable(_)) {
            return Vec::new();
        }
        // a refusal of an earlier time is over for the entries this run is told to propose again (never cleared by a proposal itself: the writer may
        // settle a refused part 1 before part 2 comes, and part 2 must not wipe that)
        let inflight = g.inflight.clone();
        g.failed.retain(|k| k.account != account || inflight.contains_key(k));
        let named: Vec<Key> = g.entries.iter().filter(|k| k.account == account && !g.inflight.contains_key(*k)).take(MAX_ENTRIES).cloned().collect();
        let out = named.iter().map(Key::named).collect();
        g.named.insert(account.to_string(), named);
        out
    }

    /// The run of `account` is over. When it was **clean** (it ended well, had no more pages, was not cancelled and had no error) the entries it
    /// named that it did not propose again are dropped: the item is gone. After any other run all stay. Returns how many were dropped.
    pub fn end_run(&self, account: &str, clean: bool) -> usize {
        let mut g = lock(&self.inner);
        let named = g.named.remove(account).unwrap_or_default();
        let mut dropped = 0;
        if clean {
            for key in named {
                if !g.seen.contains(&key) && !g.inflight.contains_key(&key) && drop_entry(&mut g, &key) {
                    dropped += 1;
                }
            }
        }
        g.seen.retain(|k| k.account != account);
        dropped
    }

    /// The writer is idle: the file is rewritten from what it holds when it is mostly dead lines. A failure keeps the file as it is (it stays valid).
    pub fn compact(&self) {
        let mut g = lock(&self.inner);
        if matches!(g.health, Health::Ready) && !g.closed && g.lines > g.entries.len() * 2 + SLACK_LINES {
            if let Err(e) = rewrite(&mut g) {
                tracing::warn!("{}", words(&g.path, &format!("could not be compacted ({e}): it is kept as it is")));
            }
        }
    }
}

/// Takes `key` out of the entries and the file; whether it was there and was taken. A line that cannot be written leaves the entry in the file, which only
/// makes the add-on propose it once more.
fn drop_entry(g: &mut Inner, key: &Key) -> bool {
    // (a ledger that was given up never writes the file again, see `Ledger::close`)
    if g.closed || !g.entries.remove(key) {
        return false;
    }
    g.failed.remove(key);
    if let Err(e) = append(g, key, false) {
        tracing::warn!("{}", words(&g.path, &format!("could not be written ({e}): the note stays in it and is proposed once more")));
    }
    true
}

/// One line at the end of the file. A line that adds an entry is on disk when this returns (`sync_data`); a line that drops one need not be.
fn append(g: &mut Inner, key: &Key, add: bool) -> std::io::Result<()> {
    if g.rewrite {
        rewrite(g)?;
    }
    if g.file.is_none() {
        if let Some(dir) = g.path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        g.file = Some(crate::fsutil::open_append(&g.path)?);
    }
    let text = Line::of(key, add).text();
    let wrote = match g.file.as_mut() {
        Some(f) => f.write_all(text.as_bytes()).and_then(|()| if add { f.sync_data() } else { Ok(()) }),
        None => Err(std::io::Error::other("the ledger is not open")),
    };
    match wrote {
        Ok(()) => {
            g.lines += 1;
            Ok(())
        }
        Err(e) => {
            // (a half line may be at the end now: the next append starts the file again from what is held)
            g.file = None;
            g.rewrite = true;
            Err(e)
        }
    }
}

/// The file written again from the entries, in one step (an old file is replaced whole or not at all).
fn rewrite(g: &mut Inner) -> std::io::Result<()> {
    let bytes: String = g.entries.iter().map(|k| Line::of(k, true).text()).collect();
    if let Some(dir) = g.path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    crate::fsutil::write_atomic(&g.path, bytes.as_bytes())?;
    g.file = None;
    g.lines = g.entries.len();
    g.rewrite = false;
    Ok(())
}

#[cfg(test)]
#[path = "ledger_tests.rs"]
mod tests;
