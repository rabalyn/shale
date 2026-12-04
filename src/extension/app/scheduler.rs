//! The host schedules the sync of an add-on's accounts (EXT-105, ZAM-030 to ZAM-035): a run of an account starts when Shale
//! starts (`sync_on_start`), every `sync_hours` hours, and by hand; one run per account at a time (a retention of the add-on's notes, EXT-102, asks [`Scheduler::is_running`] first); progress is the add-on's
//! `progress` (its key is [`cancel_key`]) in the busy list, and Cancel there or on the account sends `tasks/cancel` with
//! that key. A result that says `needs_confirm` waits for the person: only a yes calls `sync` again, with `confirmed: true`.
//!
//! A run is one `sync` request for the account with the collection [`COLLECTION`], which means everything the account has: the
//! add-on holds its own cursors (EXT-103), so the host sends no token. Nothing here knows an add-on by name, and nothing blocks
//! the UI thread: the request is waited for on a thread of its own.
//!
//! Whether this computer runs the syncs of a vault is the caller's (`device.rs`); [`Scheduler::due`] only counts the time.

use crate::extension::accounts::Account;
use crate::extension::host::Requester;
use serde_json::to_value;
use shale_source_protocol::{methods, NeedsConfirm, SyncParams, SyncResult, TaskCancel};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The collection of a scheduled run: everything the account has.
pub const COLLECTION: &str = "*";

/// The most `sync` calls of one run (an add-on that always says `more` does not keep a run for ever).
const MAX_ROUNDS: usize = 10_000;

/// How long the worker waits for an answer before it looks at Cancel again.
const SLICE: Duration = Duration::from_millis(100);

/// The key of a run's task: what the add-on reports `progress` under and what Cancel names in `tasks/cancel`.
pub fn cancel_key(account: &str) -> String {
    format!("sync:{account}")
}

/// An add-on and one of its accounts.
pub type Key = (String, String);

/// How a run ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    Done,
    Cancelled,
    /// The run waits for the person's yes and has written nothing (EXT-105).
    NeedsConfirm(NeedsConfirm),
    Failed(String),
}

impl Outcome {
    /// The result in words for the account's row (ZAM-035).
    pub fn text(&self) -> String {
        match self {
            Outcome::Done => "The last sync finished.".to_string(),
            Outcome::Cancelled => "The last sync was cancelled.".to_string(),
            Outcome::NeedsConfirm(n) => format!("The first sync would fetch {} {} and waits for your yes.", n.count, n.what.as_deref().unwrap_or("items")),
            Outcome::Failed(why) => format!("The last sync failed: {why}"),
        }
    }
}

/// What the run says about the vault it is for, when the add-on negotiated what carries it (the step that serves `vault-state`
/// and `vault-layout` fills these: an opaque vault id, never a path, EXT-103, and the time zone as a POSIX TZ rule, EXT-099).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Target {
    pub vault: Option<String>,
    pub time_zone: Option<String>,
}

/// A run that ended, as the window takes it in.
#[derive(Debug, PartialEq, Eq)]
pub struct Done {
    pub addon: String,
    pub account: String,
    pub outcome: Outcome,
}

struct Run {
    cancel: Arc<AtomicBool>,
    rx: Receiver<Outcome>,
}

/// The runs of the accounts of every add-on and what they found.
#[derive(Default)]
pub struct Scheduler {
    runs: HashMap<Key, Run>,
    /// the result of the last run of each account in this session
    last: HashMap<Key, Outcome>,
    /// the runs that wait for a yes
    pub(super) asks: BTreeMap<Key, NeedsConfirm>,
    /// when each account started in each vault, for the interval
    started: HashMap<(PathBuf, Key), Instant>,
}

fn key(addon: &str, account: &str) -> Key {
    (addon.to_string(), account.to_string())
}

/// One run: `sync` until the add-on has no more (`more`), asking `tasks/cancel` once when Cancel was pressed.
fn work(requester: &Requester, mut params: SyncParams, cancel: &AtomicBool) -> Outcome {
    let mut cancel_sent = false;
    for _ in 0..MAX_ROUNDS {
        let Ok(value) = to_value(&params) else { return Outcome::Failed("the sync request could not be made".into()) };
        let pending = requester.request(methods::SYNC, value);
        let answer = loop {
            if cancel.load(Ordering::SeqCst) && !cancel_sent {
                cancel_sent = true;
                if let Ok(c) = to_value(TaskCancel { key: cancel_key(&params.account) }) {
                    let _ = requester.request(methods::TASKS_CANCEL, c);
                }
            }
            if let Some(a) = pending.wait(SLICE) {
                break a;
            }
        };
        let result: SyncResult = match answer {
            Ok(v) => match serde_json::from_value(v) {
                Ok(r) => r,
                Err(e) => return Outcome::Failed(format!("the add-on's answer to the sync is not a result: {e}")),
            },
            Err(e) => return if cancel.load(Ordering::SeqCst) { Outcome::Cancelled } else { Outcome::Failed(e.message) },
        };
        if let Some(n) = result.needs_confirm.filter(|_| !params.confirmed) {
            return Outcome::NeedsConfirm(n);
        }
        if cancel.load(Ordering::SeqCst) {
            return Outcome::Cancelled;
        }
        if !result.more {
            return Outcome::Done;
        }
        params.token = None;
    }
    Outcome::Failed("the add-on kept asking for more".into())
}

impl Scheduler {
    pub fn is_running(&self, addon: &str, account: &str) -> bool {
        self.runs.contains_key(&key(addon, account))
    }

    /// A run is going.
    #[cfg(test)]
    pub fn busy(&self) -> bool {
        !self.runs.is_empty()
    }

    /// The result of the last run of the account in this session, if there was one.
    pub fn last(&self, addon: &str, account: &str) -> Option<&Outcome> {
        self.last.get(&key(addon, account))
    }

    /// The question of a run that waits for the person's yes (EXT-105).
    pub fn ask(&self, addon: &str, account: &str) -> Option<&NeedsConfirm> {
        self.asks.get(&key(addon, account))
    }

    /// Whether the account is due in the vault at `vault`: never run there in this session and `sync_on_start`, or its interval
    /// has passed since the start of the last run (ZAM-033). An account that is running or waits for a yes is not due.
    pub fn due(&mut self, addon: &str, account: &Account, vault: &Path, now: Instant) -> bool {
        let k = key(addon, &account.id);
        if self.runs.contains_key(&k) || self.asks.contains_key(&k) {
            return false;
        }
        let at = (vault.to_path_buf(), k);
        match self.started.get(&at) {
            None if account.sync_on_start => true,
            None => {
                // no run at start: the interval counts from now
                self.started.insert(at, now);
                false
            }
            Some(t) => account.sync_hours > 0 && now.saturating_duration_since(*t) >= Duration::from_secs(u64::from(account.sync_hours) * 3600),
        }
    }

    /// Starts a run of `account`; `vault` is the folder it is for (the interval counts from now). `notify` is called when it
    /// ends. An error says why not: one runs already.
    pub fn start(&mut self, requester: Requester, addon: &str, account: &str, vault: &Path, target: &Target, confirmed: bool, notify: impl FnOnce() + Send + 'static) -> Result<(), String> {
        let k = key(addon, account);
        if self.runs.contains_key(&k) {
            return Err("a sync of this account is running already".to_string());
        }
        self.asks.remove(&k);
        self.started.insert((vault.to_path_buf(), k.clone()), Instant::now());
        let params = SyncParams { account: account.to_string(), collection: COLLECTION.to_string(), token: None, vault: target.vault.clone(), time_zone: target.time_zone.clone(), confirmed };
        let cancel = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&cancel);
        let (tx, rx) = std::sync::mpsc::channel();
        crate::jobs::run(
            move || work(&requester, params, &flag),
            move |r| {
                let _ = tx.send(r.unwrap_or_else(Outcome::Failed));
                notify();
            },
        );
        self.runs.insert(k, Run { cancel, rx });
        Ok(())
    }

    /// Asks the run of the account to stop (Cancel on the account; the busy list's Cancel reaches the add-on the same way).
    pub fn cancel(&self, addon: &str, account: &str) {
        if let Some(r) = self.runs.get(&key(addon, account)) {
            r.cancel.store(true, Ordering::SeqCst);
        }
    }

    /// The person's answer to a question: the run is over either way; the caller starts it again with `confirmed` after a yes.
    /// Whether there was a question.
    pub fn answer(&mut self, addon: &str, account: &str) -> bool {
        self.asks.remove(&key(addon, account)).is_some()
    }

    /// The runs that ended. A run that asks is remembered in [`Scheduler::ask`]; the result is kept for [`Scheduler::last`].
    pub fn poll(&mut self) -> Vec<Done> {
        let mut done = Vec::new();
        let keys: Vec<Key> = self.runs.keys().cloned().collect();
        for k in keys {
            let got = match self.runs.get(&k).map(|r| r.rx.try_recv()) {
                Some(Err(TryRecvError::Empty)) | None => continue,
                Some(Ok(outcome)) => outcome,
                Some(Err(TryRecvError::Disconnected)) => Outcome::Failed("the sync stopped without a result".to_string()),
            };
            self.runs.remove(&k);
            match &got {
                Outcome::NeedsConfirm(n) => {
                    self.asks.insert(k.clone(), n.clone());
                }
                _ => {
                    self.asks.remove(&k);
                }
            }
            self.last.insert(k.clone(), got.clone());
            done.push(Done { addon: k.0, account: k.1, outcome: got });
        }
        done
    }

    /// The account was removed: what is kept of it goes (a run that is going is asked to stop).
    pub fn forget(&mut self, addon: &str, account: &str) {
        let k = key(addon, account);
        self.cancel(addon, account);
        self.last.remove(&k);
        self.asks.remove(&k);
        self.started.retain(|(_, a), _| *a != k);
    }
}

#[cfg(test)]
#[path = "scheduler_tests.rs"]
mod tests;
