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
use crate::extension::host::{Pending, Requester};
use serde_json::{to_value, Value};
use shale_source_protocol::framing::RpcError;
use shale_source_protocol::{methods, AccountRecord, AccountSchema, NeedsConfirm, PendingProposal, SyncCounts, SyncParams, SyncResult, TaskCancel, UsagePrune, UsagePruned};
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
    shale_source_protocol::sync_task_key(account)
}

/// The reserved name of the field of an `account_schema` that says how often the account's run is made, in minutes (EXT-310): 0 is "only when Shale starts and by
/// hand", anything else is taken as at least [`MIN_POLL_MINUTES`] and at most [`MAX_POLL_MINUTES`]. No add-on is named: any add-on that declares a field of this name has it.
pub const POLL_FIELD: &str = "poll_minutes";
/// The fewest minutes between two runs a person may ask for.
pub const MIN_POLL_MINUTES: u64 = 2;
/// The most minutes between two runs a person may ask for: a day.
pub const MAX_POLL_MINUTES: u64 = 1440;

/// The time between two runs of an account: the value of the reserved field `poll_minutes` when the account has one (EXT-310), else its `sync_hours` (EXT-105); none: no
/// regular run.
fn interval(account: &Account) -> Option<Duration> {
    let minutes = account.values.get(POLL_FIELD).and_then(|v| v.as_u64().or_else(|| v.as_f64().filter(|f| f.is_finite() && *f >= 0.0).map(|f| f as u64)));
    match minutes {
        Some(0) => None,
        Some(m) => Some(Duration::from_secs(m.clamp(MIN_POLL_MINUTES, MAX_POLL_MINUTES) * 60)),
        None => (account.sync_hours > 0).then(|| Duration::from_secs(u64::from(account.sync_hours) * 3600)),
    }
}

/// The fewest time between two tries to start a run of an account, whatever the caller asks: a try that fails before the run starts (the folder is refused, the add-on does
/// not start) is not made again every frame (FRG-201).
pub const TRY_GAP: Duration = Duration::from_secs(60);

/// The account as the scheduler counts its time: one saved before its add-on declared `poll_minutes` has no value for it, and the `default` of the add-on's own field counts (EXT-310).
/// An add-on that does not declare the field is counted as before (its `sync_hours`).
pub fn with_poll_default(mut account: Account, schema: Option<&AccountSchema>) -> Account {
    if account.values.get(POLL_FIELD).is_none_or(serde_json::Value::is_null) {
        if let Some(default) = schema.and_then(|s| s.fields.iter().find(|f| f.id == POLL_FIELD)).and_then(|f| f.default.clone()) {
            account.values.insert(POLL_FIELD.to_string(), default);
        }
    }
    account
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

/// What the run says about the vault and the account it is for (EXT-099, EXT-103, EXT-104): an opaque vault id, never a path, and the
/// computer's time zone as a POSIX TZ rule (`app/target.rs` makes both), the account's record (the host's fields and the schema's
/// values, never a secret) and the horizon of the fetch in months (ZAM-049).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Target {
    pub vault: Option<String>,
    pub time_zone: Option<String>,
    pub record: Option<AccountRecord>,
    pub horizon_months: Option<u32>,
    /// the person said yes to the question of a big first sync (EXT-105)
    pub confirmed: bool,
    /// the person started the run ("Sync now"): the add-on may ask again what a scheduled run does not (ZAM-059)
    pub manual: bool,
    /// the proposals that the host accepted and has not written yet, which the add-on proposes again whatever its sync point says (feature
    /// `sync-pending`, EXT-289)
    pub pending: Vec<PendingProposal>,
    /// The token the host's index holds for the collection `*` (EXT-310): an add-on that keeps its cursors there (the forge add-on) gets them back with the
    /// first `sync` of the run, so a lost or cleared index is a full run and the cursor and the data cannot disagree. None for an add-on that sends no such token.
    pub index_token: Option<String>,
}

/// A run that ended, as the window takes it in.
#[derive(Debug, PartialEq)]
pub struct Done {
    pub addon: String,
    pub account: String,
    pub outcome: Outcome,
    /// What the run did, when the add-on said (ZAM-035).
    pub counts: Option<SyncCounts>,
}

/// How a run ended and what it counted.
type Finished = (Outcome, Option<SyncCounts>);

struct Run {
    cancel: Arc<AtomicBool>,
    rx: Receiver<Finished>,
    /// The vault it was started for.
    vault: PathBuf,
    /// Another vault was bound, or none (EXT-410): the run was asked to stop and ends as cancelled whatever it answers.
    left: bool,
}

/// A retention that runs (`usage/prune`).
struct Retention {
    /// The id of the cache it is for.
    cache: String,
    rx: Receiver<Result<u64, String>>,
    cancel: Arc<AtomicBool>,
    /// Another vault was bound, or none (EXT-410): the retention was asked to stop and ends with words, unless it had ended well.
    left: bool,
}

/// What a retention that was left says when it did not end well (EXT-410).
const LEFT_RETENTION: &str = "the retention was stopped because another vault was opened (or this one was closed): what it retired stays retired, the next cleanup goes on";

/// The counts of a run in one line for the account's row, as the line of ZAM-035 has always been (`7 new, 0 changed, ...`).
/// `conflicts` and `logos` are what the host counted when it wrote the notes (EXT-098, EXT-101) and are added to the add-on's.
pub fn counts_line(c: &SyncCounts, conflicts: u32, logos: u32) -> String {
    let mut parts = vec![format!("{} new", c.new), format!("{} changed", c.changed), format!("{} unchanged", c.unchanged)];
    let mut more = |n: u32, what: &str| {
        if n > 0 {
            parts.push(format!("{n} {what}"));
        }
    };
    more(c.files, "files");
    more(c.too_big, "files too big");
    more(logos, "repeated logos left out");
    more(c.gone, "gone");
    more(c.skipped, "skipped (older than the limit, or removed by the retention)");
    more(c.conflicts + conflicts, "conflict copies");
    more(c.failed, "failed");
    let mut line = parts.join(", ");
    // what the run says in words (a repository that was not found, a limit that cut a list, EXT-313)
    for note in &c.notes {
        line.push_str(". ");
        line.push_str(note.trim().trim_end_matches('.'));
    }
    if !c.lacked.is_empty() {
        line.push_str(&format!(". The token could not read: {}", c.lacked.join(", ")));
    }
    line
}

/// The runs of the accounts of every add-on and what they found.
#[derive(Default)]
pub struct Scheduler {
    runs: HashMap<Key, Run>,
    /// the result of the last run of each account in this session, and what it counted
    last: HashMap<Key, Finished>,
    /// what the host counted while it wrote the notes of the account's last run: conflict copies and repeated logos left out
    written: HashMap<Key, (u32, u32, u32)>,
    /// the runs that wait for a yes
    pub(super) asks: BTreeMap<Key, NeedsConfirm>,
    /// when each account started in each vault, for the interval
    started: HashMap<(PathBuf, Key), Instant>,
    /// when a start of each account in each vault last failed before the run began ([`Scheduler::tried`]): it is not made again before [`TRY_GAP`]
    tried: HashMap<(PathBuf, Key), Instant>,
    /// The time the caller gave last ([`Scheduler::tell_time`], [`Scheduler::due`], [`Scheduler::tried`]): the time a run that starts after it is counted from, so the clock is the one the caller gives (DEV-130).
    now: Option<Instant>,
    /// the retentions that run (`usage/prune`, EXT-102): one per account, never together with a sync of it (ZAM-049)
    prunes: HashMap<Key, Retention>,
}

/// A retention run that ended.
#[derive(Debug, PartialEq, Eq)]
pub struct PruneDone {
    pub addon: String,
    /// The id of the cache whose cleanup it was (`usage/prune`'s `id`).
    pub cache: String,
    pub account: String,
    /// How many notes the add-on retired, or why it stopped.
    pub result: Result<u64, String>,
}

fn key(addon: &str, account: &str) -> Key {
    (addon.to_string(), account.to_string())
}

/// Waits for the answer to `pending`. When `cancel` is set (Cancel on the account, or the vault of the work was left, EXT-410) it asks the add-on once, with
/// `sent` remembering that it did, to stop the task of `account` (`tasks/cancel`, key [`cancel_key`]: a run and a retention of one account never overlap).
fn wait_cancelling(requester: &Requester, pending: &Pending, cancel: &AtomicBool, sent: &mut bool, account: &str) -> Result<Value, RpcError> {
    loop {
        if cancel.load(Ordering::SeqCst) && !*sent {
            *sent = true;
            if let Ok(c) = to_value(TaskCancel { key: cancel_key(account) }) {
                let _ = requester.request(methods::TASKS_CANCEL, c);
            }
        }
        if let Some(answer) = pending.wait(SLICE) {
            return answer;
        }
    }
}

/// One run: `sync` until the add-on has no more (`more`), asking `tasks/cancel` once when Cancel was pressed.
fn work(requester: &Requester, mut params: SyncParams, cancel: &AtomicBool) -> Finished {
    let mut cancel_sent = false;
    let mut counts: Option<SyncCounts> = None;
    for _ in 0..MAX_ROUNDS {
        let Ok(value) = to_value(&params) else { return (Outcome::Failed("the sync request could not be made".into()), None) };
        let pending = requester.request(methods::SYNC, value);
        let answer = wait_cancelling(requester, &pending, cancel, &mut cancel_sent, &params.account);
        let result: SyncResult = match answer {
            Ok(v) => match serde_json::from_value(v) {
                Ok(r) => r,
                Err(e) => return (Outcome::Failed(format!("the add-on's answer to the sync is not a result: {e}")), None),
            },
            // (a run that failed says what it did in the error's data, ZAM-035)
            Err(e) => {
                let failed_counts = e.data.and_then(|d| serde_json::from_value::<SyncCounts>(d).ok());
                return (if cancel.load(Ordering::SeqCst) { Outcome::Cancelled } else { Outcome::Failed(e.message) }, failed_counts.or(counts));
            }
        };
        if let Some(n) = result.needs_confirm.filter(|_| !params.confirmed) {
            return (Outcome::NeedsConfirm(n), None);
        }
        counts = result.counts.or(counts);
        if cancel.load(Ordering::SeqCst) {
            return (Outcome::Cancelled, counts);
        }
        if !result.more {
            return (Outcome::Done, counts);
        }
        params.token = None;
    }
    (Outcome::Failed("the add-on kept asking for more".into()), counts)
}

impl Scheduler {
    pub fn is_running(&self, addon: &str, account: &str) -> bool {
        self.runs.contains_key(&key(addon, account))
    }

    /// A retention of the account's notes is going (a sync waits for it, EXT-105).
    pub fn is_pruning(&self, addon: &str, account: &str) -> bool {
        self.prunes.contains_key(&key(addon, account))
    }

    /// Why a retention of the account's notes cannot start now, or none: a sync of the account runs or waits for the person's yes, or its retention runs already
    /// (ZAM-049). The host asks it before it lets a retention wait (EXT-412), and [`Scheduler::prune`] refuses with the same words.
    pub fn prune_refusal(&self, addon: &str, account: &str) -> Option<&'static str> {
        let k = key(addon, account);
        if self.runs.contains_key(&k) || self.asks.contains_key(&k) {
            return Some("a sync of this account is running: the retention waits for it");
        }
        self.prunes.contains_key(&k).then_some("the retention of this account is running already")
    }

    /// A run of an account of `addon` or a retention of its notes is going (the matching of its contacts waits, EXT-115).
    pub fn busy_for(&self, addon: &str) -> bool {
        self.runs.keys().chain(self.prunes.keys()).any(|(a, _)| a == addon)
    }

    /// A run is going.
    #[cfg(test)]
    pub fn busy(&self) -> bool {
        !self.runs.is_empty()
    }

    /// The result of the last run of the account in this session, if there was one.
    pub fn last(&self, addon: &str, account: &str) -> Option<&Outcome> {
        self.last.get(&key(addon, account)).map(|(o, _)| o)
    }

    /// The last result of the account in words, with what the run counted (ZAM-035): `The last sync finished: 7 new, ...`.
    pub fn last_text(&self, addon: &str, account: &str) -> Option<String> {
        let (outcome, counts) = self.last.get(&key(addon, account))?;
        let (conflicts, logos, left) = self.written.get(&key(addon, account)).copied().unwrap_or_default();
        let text = match counts {
            Some(c) => format!("{}. {}", outcome.text().trim_end_matches('.'), counts_line(c, conflicts, logos)),
            None => outcome.text(),
        };
        // a note that a newer Shale wrote is left as it is: said once for the run, never per note (OWN-003)
        Some(if left > 0 { format!("{text}. {left} notes were left as they are: a newer Shale wrote their check line. Update Shale.") } else { text })
    }

    /// The host wrote notes of the account's run: `conflicts` copies of notes the person had edited and `logos` repeated files left
    /// out (EXT-098, EXT-101) are added to what the run counted.
    pub fn wrote(&mut self, addon: &str, account: &str, conflicts: u32, logos: u32, left: u32) {
        let w = self.written.entry(key(addon, account)).or_default();
        w.0 += conflicts;
        w.1 += logos;
        w.2 += left;
    }

    /// The question of a run that waits for the person's yes (EXT-105).
    pub fn ask(&self, addon: &str, account: &str) -> Option<&NeedsConfirm> {
        self.asks.get(&key(addon, account))
    }

    /// The time of this frame: a run that starts from now on counts its interval from it, so the clock is the one the caller gives (DEV-130).
    pub fn tell_time(&mut self, now: Instant) {
        self.now = Some(now);
    }

    /// The time the caller gave last (the real one when none did).
    fn clock(&self) -> Instant {
        self.now.unwrap_or_else(Instant::now)
    }

    /// A start of a run of the account in the vault failed at `now` before the run began: [`Scheduler::due`] and [`Scheduler::stale`] say no for [`TRY_GAP`], so it is not tried
    /// every frame. A run that did start has its own time (`started`); one that waits for the add-on to be free (EXT-412) did not fail and is not noted here.
    pub fn tried(&mut self, addon: &str, account: &str, vault: &Path, now: Instant) {
        self.now = Some(now);
        self.tried.insert((vault.to_path_buf(), key(addon, account)), now);
    }

    /// When the last try of the account in the vault was, for the tests.
    #[cfg(test)]
    pub fn tried_at(&self, at: &(PathBuf, Key)) -> Option<Instant> {
        self.tried.get(at).copied()
    }

    fn just_tried(&self, at: &(PathBuf, Key), now: Instant) -> bool {
        self.tried.get(at).is_some_and(|t| now.saturating_duration_since(*t) < TRY_GAP)
    }

    /// Whether the account is due in the vault at `vault`: never run there in this session and `sync_on_start`, or its interval
    /// has passed since the start of the last run (ZAM-033). An account that is running or waits for a yes is not due.
    pub fn due(&mut self, addon: &str, account: &Account, vault: &Path, now: Instant) -> bool {
        self.now = Some(now);
        let k = key(addon, &account.id);
        if self.runs.contains_key(&k) || self.asks.contains_key(&k) {
            return false;
        }
        let at = (vault.to_path_buf(), k);
        if self.just_tried(&at, now) {
            return false;
        }
        match self.started.get(&at) {
            None if account.sync_on_start => true,
            None => {
                // no run at start: the interval counts from now
                self.started.insert(at, now);
                false
            }
            Some(t) => interval(account).is_some_and(|every| now.saturating_duration_since(*t) >= every),
        }
    }

    /// Whether a view that is on screen should ask for a run of the account in the vault (FRG-201): none is going, none waits for a yes, and the last one started at least
    /// `age` ago or never in this session. The caller starts it like any other run, so there is still one run per account.
    pub fn stale(&self, addon: &str, account: &str, vault: &Path, now: Instant, age: Duration) -> bool {
        let k = key(addon, account);
        if self.runs.contains_key(&k) || self.asks.contains_key(&k) || self.prunes.contains_key(&k) {
            return false;
        }
        let at = (vault.to_path_buf(), k);
        !self.just_tried(&at, now) && self.started.get(&at).is_none_or(|t| now.saturating_duration_since(*t) >= age)
    }

    /// Starts a run of `account`; `vault` is the folder it is for (the interval counts from now). `notify` is called when it
    /// ends. An error says why not: one runs already.
    pub fn start(&mut self, requester: Requester, addon: &str, account: &str, vault: &Path, target: &Target, notify: impl FnOnce() + Send + 'static) -> Result<(), String> {
        let k = key(addon, account);
        if self.runs.contains_key(&k) {
            return Err("a sync of this account is running already".to_string());
        }
        if self.prunes.contains_key(&k) {
            return Err("the retention of this account's notes is running: a sync waits for it".to_string());
        }
        self.asks.remove(&k);
        self.written.remove(&k);
        self.started.insert((vault.to_path_buf(), k.clone()), self.clock());
        let params = SyncParams {
            account: account.to_string(),
            collection: COLLECTION.to_string(),
            token: target.index_token.clone(),
            vault: target.vault.clone(),
            time_zone: target.time_zone.clone(),
            confirmed: target.confirmed,
            manual: target.manual,
            record: target.record.clone(),
            horizon_months: target.horizon_months,
            pending: target.pending.clone(),
        };
        let cancel = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&cancel);
        let (tx, rx) = std::sync::mpsc::channel();
        crate::jobs::run(
            move || work(&requester, params, &flag),
            move |r| {
                let _ = tx.send(r.unwrap_or_else(|why| (Outcome::Failed(why), None)));
                notify();
            },
        );
        self.runs.insert(k, Run { cancel, rx, vault: vault.to_path_buf(), left: false });
        Ok(())
    }

    /// Starts the retention of an account: one `usage/prune` that the add-on answers when it has retired what is old (EXT-102). It never
    /// runs together with a sync of the account (EXT-105, ZAM-049): an error says why not. The sync waits for it in the same way.
    pub fn prune(&mut self, requester: Requester, addon: &str, params: UsagePrune, notify: impl FnOnce() + Send + 'static) -> Result<(), String> {
        let account = params.account.clone().ok_or("the retention names no account")?;
        let k = key(addon, &account);
        if let Some(why) = self.prune_refusal(addon, &account) {
            return Err(why.to_string());
        }
        let params_id = params.id.clone();
        let value = to_value(&params).map_err(|e| e.to_string())?;
        let (tx, rx) = std::sync::mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&cancel);
        crate::jobs::run(
            move || {
                let pending = requester.request(methods::USAGE_PRUNE, value);
                let mut cancel_sent = false;
                let answer = wait_cancelling(&requester, &pending, &flag, &mut cancel_sent, &account);
                answer.map_err(|e| e.message).and_then(|v| serde_json::from_value::<UsagePruned>(v).map(|p| p.retired).map_err(|e| e.to_string()))
            },
            move |r| {
                let _ = tx.send(r.and_then(|r| r));
                notify();
            },
        );
        self.prunes.insert(k, Retention { cache: params_id, rx, cancel, left: false });
        Ok(())
    }

    /// The retentions that ended.
    pub fn poll_prunes(&mut self) -> Vec<PruneDone> {
        let mut done = Vec::new();
        for k in self.prunes.keys().cloned().collect::<Vec<_>>() {
            let result = match self.prunes.get(&k).map(|r| r.rx.try_recv()) {
                Some(Err(TryRecvError::Empty)) | None => continue,
                Some(Ok(r)) => r,
                Some(Err(TryRecvError::Disconnected)) => Err("the retention stopped without a result".to_string()),
            };
            let (cache, left) = self.prunes.remove(&k).map(|r| (r.cache, r.left)).unwrap_or_default();
            // a retention of a vault that was left says so, unless it had ended well (what it retired is retired, EXT-410)
            let result = match result {
                Err(_) if left => Err(LEFT_RETENTION.to_string()),
                other => other,
            };
            done.push(PruneDone { addon: k.0, cache, account: k.1, result });
        }
        done
    }

    /// Asks the run of the account to stop (Cancel on the account; the busy list's Cancel reaches the add-on the same way).
    pub fn cancel(&self, addon: &str, account: &str) {
        if let Some(r) = self.runs.get(&key(addon, account)) {
            r.cancel.store(true, Ordering::SeqCst);
        }
    }

    /// The vault the run or the retention of `account` was started for is not the bound one any more (EXT-410): it is asked to stop (`tasks/cancel`,
    /// once), and it ends as cancelled (a retention: with words) whatever the add-on answers, without a question and with its counts. The account is due in
    /// that vault as if none had run there in this session. The window says it at every frame until the work has ended, so asking again changes nothing.
    pub fn leave(&mut self, addon: &str, account: &str) {
        let k = key(addon, account);
        if let Some(run) = self.runs.get_mut(&k) {
            run.left = true;
            run.cancel.store(true, Ordering::SeqCst);
            self.started.remove(&(run.vault.clone(), k.clone()));
        }
        if let Some(retention) = self.prunes.get_mut(&k) {
            retention.left = true;
            retention.cancel.store(true, Ordering::SeqCst);
        }
    }

    /// The account is due in the vault at `vault` as if none had run there in this session: a sync that waited for the add-on and was dropped (EXT-412).
    pub fn forget_started(&mut self, vault: &Path, addon: &str, account: &str) {
        let at = (vault.to_path_buf(), key(addon, account));
        self.started.remove(&at);
        self.tried.remove(&at);
    }

    /// The person took a sync that waited out of the line (EXT-412): an account that is due counts as started now, so it is not asked for again in the
    /// same second; one that is not due keeps its interval.
    pub fn counts_as_started(&mut self, addon: &str, account: &Account, vault: &Path) {
        let now = self.clock();
        let at = (vault.to_path_buf(), key(addon, &account.id));
        let due = match self.started.get(&at) {
            None => account.sync_on_start,
            Some(t) => interval(account).is_some_and(|every| now.saturating_duration_since(*t) >= every),
        };
        if due {
            self.started.insert(at, now);
        }
    }

    /// The vault at `vault` is not the open one any more: every question that waits for a yes goes, and the account is due in that vault as if none had run
    /// there (EXT-410). A yes would start the run in the vault that is open then.
    pub fn leave_asks(&mut self, vault: &Path) {
        let asked: Vec<Key> = std::mem::take(&mut self.asks).into_keys().collect();
        self.started.retain(|(v, k), _| v != vault || !asked.contains(k));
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
            let (got, counts) = match self.runs.get(&k).map(|r| r.rx.try_recv()) {
                Some(Err(TryRecvError::Empty)) | None => continue,
                Some(Ok(finished)) => finished,
                Some(Err(TryRecvError::Disconnected)) => (Outcome::Failed("the sync stopped without a result".to_string()), None),
            };
            // a run that left its vault is cancelled, whatever came, and puts no question to the person (EXT-410)
            let left = self.runs.remove(&k).is_some_and(|r| r.left);
            let got = if left { Outcome::Cancelled } else { got };
            match &got {
                Outcome::NeedsConfirm(n) => {
                    self.asks.insert(k.clone(), n.clone());
                }
                _ => {
                    self.asks.remove(&k);
                }
            }
            self.last.insert(k.clone(), (got.clone(), counts.clone()));
            done.push(Done { addon: k.0, account: k.1, outcome: got, counts });
        }
        done
    }

    /// The account was removed: what is kept of it goes (a run that is going is asked to stop).
    pub fn forget(&mut self, addon: &str, account: &str) {
        let k = key(addon, account);
        self.cancel(addon, account);
        self.last.remove(&k);
        self.written.remove(&k);
        self.asks.remove(&k);
        self.started.retain(|(_, a), _| *a != k);
        self.tried.retain(|(_, a), _| *a != k);
    }
}

#[cfg(test)]
#[path = "scheduler_tests.rs"]
mod tests;
