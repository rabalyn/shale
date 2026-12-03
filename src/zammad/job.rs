//! The background tasks of the Zammad accounts (ZAM-030, ZAM-033, ZAM-035, ZAM-044): a sync is one
//! task per account in the busy registry with progress and Cancel, never two at once; it runs when
//! the person asks, at the start and every N hours, and only on the one device the vault names. The
//! check of an account and the preview of a query are tasks too.

use super::account::{self, Checked, ZammadAccount, ZammadAccountEntry};
use super::client::{Client, Error};
use super::query::{self, Preview};
use super::state;
use super::sync::{self, Run, RunResult};
use crate::busy::{Busy, Job, Key};
use crate::secret::Secret;
use crate::vault_state::VaultSettings;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// One sync of an account (the subject of the key is the account's name).
pub const ZAMMAD_SYNC: Key = Key::new("zammad-sync");
/// The check of an account in its form.
pub const ZAMMAD_CHECK: Key = Key::new("zammad-check");
/// The preview of a query in the form of an account.
pub const ZAMMAD_PREVIEW: Key = Key::new("zammad-preview");

/// The matching of the contacts with the own address book after a change of an own note (ZAM-065).
pub const ZAMMAD_MATCH: Key = Key::new("zammad-match");

/// What the window knows of the matching that follows the own address book (ZAM-065).
#[derive(Default)]
pub struct Rematch {
    /// the vault (`Vault::uid`) the rest is about
    pub(crate) vault: Option<u64>,
    /// the `generation` of the vault's index when last seen
    pub(crate) generation: u64,
    /// the index changed at this time and nobody looked at the own notes since (the change must settle first)
    pub(crate) since: Option<Instant>,
    /// what the own notes were when the matching last ran for them
    pub(crate) seen: Option<u64>,
    /// the matching runs: it ends with the errors it found, in words
    pub(crate) job: Option<Job<Vec<String>>>,
}

/// Who the client of a task logs in as.
#[derive(Clone)]
pub enum Auth {
    /// the token typed in the form
    Typed(Secret),
    /// the saved account: its token comes from the keyring
    Saved(Box<ZammadAccountEntry>),
}

impl Auth {
    fn client(&self, account: &ZammadAccount) -> Result<Client, Error> {
        match self {
            Auth::Typed(t) => Client::new(&account.base(), t.clone()),
            Auth::Saved(e) => e.client(),
        }
    }
}

/// Where and how a sync runs.
pub struct Target<'a> {
    /// the vault's folder
    pub root: &'a Path,
    /// the vault's settings: they name the addons folder
    pub settings: &'a VaultSettings,
    /// the person said yes to a seed over the limit (ZAM-031)
    pub confirmed: bool,
    /// the time before which a ticket is not fetched (ZAM-049)
    pub horizon: Option<i64>,
}

/// A finished sync, as the window takes it in.
pub struct Done {
    pub account: String,
    pub root: PathBuf,
    pub result: Result<RunResult, String>,
}

struct Running {
    account: String,
    root: PathBuf,
    job: Job<RunResult>,
}

/// A saved account on its way into the settings: its token goes into the keyring first, which may be slow.
pub struct Saving {
    pub job: Job<ZammadAccountEntry>,
    /// the name of the account it replaces (an edit), else None
    pub replaces: Option<String>,
}

/// What the window knows of the syncs.
#[derive(Default)]
pub struct ZammadState {
    pub saving: Option<Saving>,
    running: Vec<Running>,
    /// the result of the last run of each account in this session (ZAM-035)
    pub results: HashMap<String, RunResult>,
    /// seeds that wait for the person's yes: the account and the number of tickets (ZAM-031)
    pub asks: Vec<(String, u64)>,
    /// when each account started in each vault, for the interval (ZAM-033)
    started: HashMap<(PathBuf, String), Instant>,
    pub form: Option<super::account_ui::Form>,
    pub(crate) rematch: Rematch,
}

impl ZammadState {
    pub fn is_running(&self, account: &str) -> bool {
        self.running.iter().any(|r| r.account == account)
    }

    /// A sync of any account runs (the retention waits for it, ZAM-049).
    pub fn any_running(&self) -> bool {
        !self.running.is_empty()
    }

    /// Whether the account is due: never run in this vault in this session and "at start" is on, or
    /// its interval has passed since the start of the last run (ZAM-033).
    pub fn due(&mut self, account: &ZammadAccount, root: &Path, now: Instant) -> bool {
        let key = (root.to_path_buf(), account.name.clone());
        match self.started.get(&key) {
            None if account.sync_on_start => true,
            None => {
                // no run at start: the interval counts from now
                self.started.insert(key, now);
                false
            }
            Some(t) => account.sync_hours > 0 && now.saturating_duration_since(*t) >= Duration::from_secs(u64::from(account.sync_hours) * 3600),
        }
    }

    /// Start a sync of the account into the vault `to` names (ZAM-030). False when one of this account runs already.
    /// `notify` repaints the window when it ends.
    pub fn start(&mut self, busy: &Busy, entry: &ZammadAccountEntry, to: Target, notify: impl FnOnce() + Send + 'static) -> bool {
        let Target { root, settings, confirmed, horizon } = to;
        let name = entry.account.name.clone();
        self.started.insert((root.to_path_buf(), name.clone()), Instant::now());
        let Some(mut task) = busy.begin(ZAMMAD_SYNC.with(&name), format!("Syncing the Zammad tickets of “{name}”…")) else { return false };
        let cancel = task.cancellable();
        let labeller = task.labeller();
        let (e, r, settings) = (entry.clone(), root.to_path_buf(), settings.clone());
        let job = task.run(
            move || {
                let mut result = RunResult::default();
                let client = match e.client() {
                    Ok(c) => c,
                    Err(err) => {
                        result.stopped = Some(account::failure_text(&err));
                        return result;
                    }
                };
                let state_path = state::path_for_run(&state::dir(), &e.account.name, &r);
                sync::run(&Run { account: &e.account, client: &client, root: &r, settings: &settings, state_path: &state_path, confirmed, cancel: &cancel, horizon }, |done, total| labeller.step(&format!("{done} of {total}")))
            },
            notify,
        );
        self.running.push(Running { account: name, root: root.to_path_buf(), job });
        true
    }

    /// Ask the running sync of the account to stop; it ends after the ticket it is writing.
    pub fn cancel(&self, account: &str) {
        if let Some(r) = self.running.iter().find(|r| r.account == account) {
            r.job.cancel();
        }
    }

    /// The syncs that ended. A seed that asks is remembered in `asks`; the result is kept in `results`.
    pub fn poll(&mut self) -> Vec<Done> {
        let mut done = Vec::new();
        let mut i = 0;
        while i < self.running.len() {
            match self.running[i].job.try_recv() {
                Err(std::sync::mpsc::TryRecvError::Empty) => i += 1,
                got => {
                    let r = self.running.remove(i);
                    let result = match got {
                        Ok(Ok(res)) => Ok(res),
                        Ok(Err(panic)) => Err(panic),
                        Err(_) => Err("the sync stopped without a result".to_string()),
                    };
                    if let Ok(res) = &result {
                        if let Some(n) = res.ask {
                            self.asks.retain(|(a, _)| *a != r.account);
                            self.asks.push((r.account.clone(), n));
                        } else {
                            self.asks.retain(|(a, _)| *a != r.account);
                        }
                        self.results.insert(r.account.clone(), res.clone());
                    }
                    done.push(Done { account: r.account, root: r.root, result });
                }
            }
        }
        done
    }

    /// Any task of the Zammad accounts runs (a test that settles the window waits for them, DEV-041).
    #[cfg(test)]
    pub fn busy(&self) -> bool {
        !self.running.is_empty() || self.saving.is_some() || self.rematch.job.is_some() || self.rematch.since.is_some() || self.form.as_ref().is_some_and(super::account_ui::Form::busy)
    }
}

/// The check of the account in its form (ZAM-002), as a task.
pub fn start_check(busy: &Busy, account: &ZammadAccount, auth: Auth, notify: impl FnOnce() + Send + 'static) -> Option<Job<Result<Checked, Error>>> {
    let a = account.clone();
    busy.spawn(ZAMMAD_CHECK.with(&account.name), "Checking the Zammad account…", move || auth.client(&a).and_then(|c| account::check(&c)), notify)
}

/// The count and the first titles of a query (ZAM-015), as a task.
pub fn start_preview(busy: &Busy, account: &ZammadAccount, auth: Auth, text: String, slot: usize, notify: impl FnOnce() + Send + 'static) -> Option<Job<Result<Preview, Error>>> {
    let a = account.clone();
    busy.spawn(ZAMMAD_PREVIEW.with(&format!("{}\u{1f}{slot}", account.name)), "Asking Zammad about the query…", move || auth.client(&a).and_then(|c| query::preview(&c, &text)), notify)
}

#[cfg(test)]
#[path = "job_tests.rs"]
mod tests;
