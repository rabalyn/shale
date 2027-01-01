//! The queue of an add-on's syncs and retentions in the add-on state (EXT-412, #1514): what waits in [`super::queue::Waiting`] starts here, one at a time per
//! add-on, and goes when it could never start. [`AddonsApp`] owns the state; this file is its methods.
//!
//! An entry that starts does what a sync or a retention that did not wait does (`sync_with`, `prune`): the same functions, with what is true now. One that
//! cannot start is dropped, or fails with the words, and the next one of the add-on gets its turn in the same frame.

use super::accounts::Prune;
use super::page::name_of;
use super::queue::{Entry, Retentions, Work, LEFT_WAITING, RETENTION_OFF};
use super::scheduler::{Done, Outcome, PruneDone};
use super::{AddonsApp, RunEnv};
use crate::chat::Waker;
use crate::extension::accounts::model;
use crate::extension::host::Status;
use serde_json::{Map, Value};
use std::path::Path;

/// Why an entry did not start: it is dropped without a word (the account is due again), or it fails and says why.
enum Refused {
    Dropped(String),
    Failed(String),
}

impl AddonsApp {
    /// The retentions that are on now (EXT-412): the window hands them over every frame before [`AddonsApp::schedule`], from the settings of that frame, whole.
    /// A retention that waits for its add-on to be free reads its months and its action here when its turn comes, and does not begin when it is not here.
    pub fn set_retentions(&mut self, retentions: Retentions) {
        self.retentions = retentions;
    }

    /// Something waits for an add-on to be free.
    pub fn has_waiting(&self) -> bool {
        !self.queue.is_empty()
    }

    /// An answer of something that did not start waits for the window to take it in (`poll_syncs`, `poll_prunes`): the window comes back for it.
    pub fn answers_waiting(&self) -> bool {
        self.queue.has_answers()
    }

    /// Every frame, first thing of [`AddonsApp::schedule`]: for each add-on that has something waiting and is free (no run, no retention, no matching of its
    /// contacts, the source folders not moving, not in the pause after a crash), the first entry starts; one that cannot start is dropped or fails and the next one is tried. Returns the ids
    /// of the add-ons something was started for.
    pub(super) fn run_queue(&mut self, addons: &Map<String, Value>, enabled: &[String], root: &Path, me: &str, waker: &Waker) -> Vec<String> {
        let mut started = Vec::new();
        for id in self.queue.addons() {
            // an add-on that is not installed, not switched on or stopped by the person never gets something started by the queue (EXT-283)
            if !self.is_installed(&id) || !enabled.contains(&id) || self.is_stopped_by_person(&id) {
                let why = format!("the retention did not begin: {} is not installed, is switched off or was stopped", name_of(&id));
                for entry in self.queue.take_where(|e| e.addon == id) {
                    self.drop_entry(entry, &why);
                }
                continue;
            }
            // (a request of an earlier binding that is still open: the add-on's `vault/*` requests are refused until it ends, so what waits goes on waiting,
            // EXT-411; or one about its caches, which it answers soon and refuses a run as busy until then)
            if self.paused || self.is_preparing(&id) || self.scheduler.busy_for(&id) || self.matching.running(&id) || self.request_in_the_way(&id) {
                continue;
            }
            // the add-on died and is started again after a pause, in which the host refuses every request: what waits keeps its place, and the change of the
            // status brings the frame in which it starts. (After a crash loop or a refusal nothing starts it again: the entries start, fail and are told.)
            if matches!(self.status(&id), Some(Status::Restarting { .. })) {
                continue;
            }
            while let Some(entry) = self.queue.take_first(&id) {
                match self.start_entry(addons, enabled, root, me, waker, &entry) {
                    Ok(()) => {
                        started.push(id.clone());
                        break;
                    }
                    Err(Refused::Dropped(why)) => self.drop_entry(entry, &why),
                    Err(Refused::Failed(why)) => self.fail_entry(entry, why),
                }
            }
        }
        started
    }

    /// Starts `entry` when it is still for what is open now.
    fn start_entry(&mut self, addons: &Map<String, Value>, enabled: &[String], root: &Path, me: &str, waker: &Waker, entry: &Entry) -> Result<(), Refused> {
        if entry.vault.as_path() != root {
            return Err(Refused::Dropped(LEFT_WAITING.to_string()));
        }
        let Some(account) = model::read(addons, &entry.addon).into_iter().find(|a| a.id == entry.account) else {
            return Err(Refused::Dropped("the retention did not begin: the account was removed".to_string()));
        };
        match &entry.work {
            Work::Sync { confirmed, manual } => {
                // a scheduled sync is for the computer that syncs the vault: another one was named since it was asked for
                if !confirmed && !manual && !self.syncs_here(root, &entry.addon, me) {
                    return Err(Refused::Dropped(String::new()));
                }
                self.start_sync(addons, &entry.addon, &entry.account, root, (*confirmed, *manual), &RunEnv { enabled, waker }).map_err(Refused::Failed)
            }
            Work::Retention { cache } => {
                // the setting of now, not the one of the moment of asking: a retention that was switched off, or waits for the person's yes again, does not begin
                let Some((months, action)) = self.retentions.get(&(entry.addon.clone(), cache.clone())) else {
                    return Err(Refused::Dropped(RETENTION_OFF.to_string()));
                };
                let job = Prune { addon: &entry.addon, cache, months: *months, action: action.clone() };
                self.begin_prune(&account, &job, root, waker).map_err(Refused::Failed)
            }
        }
    }

    /// An entry that will not start: a sync is due again in its vault as if none had run there, a retention is answered with `why`, so the job of the data usage that
    /// counts its accounts ends. It never calls `retention_ended`: the retention never began, and the services' work of the account may be a sync that runs (EXT-412).
    fn drop_entry(&mut self, entry: Entry, why: &str) {
        match entry.work {
            Work::Sync { .. } => self.scheduler.forget_started(&entry.vault, &entry.addon, &entry.account),
            Work::Retention { cache, .. } => self.queue.answer_prune(PruneDone { addon: entry.addon, cache, account: entry.account, result: Err(why.to_string()) }),
        }
    }

    /// An entry that failed to start with `why`: the person's sync (by hand or after a yes) is told like a run that failed; a scheduled one is quiet and is due again
    /// (it never set its start); a retention is answered with the words.
    pub(super) fn fail_entry(&mut self, entry: Entry, why: String) {
        match entry.work {
            Work::Sync { confirmed, manual } => {
                if confirmed || manual {
                    self.queue.answer_sync(Done { addon: entry.addon, account: entry.account, outcome: Outcome::Failed(why), counts: None });
                }
            }
            Work::Retention { cache, .. } => self.queue.answer_prune(PruneDone { addon: entry.addon, cache, account: entry.account, result: Err(why) }),
        }
    }

    /// The vault the services are bound to changed (EXT-412): every entry that is not for the vault `root` goes, and every one when only the addons folder of the same
    /// vault changed (`same_root`). An entry for `root` that was asked for in the same frame, before the window bound it, stays.
    pub(super) fn drop_waiting_for_switch(&mut self, root: Option<&Path>, same_root: bool) {
        for entry in self.queue.take_where(|e| same_root || Some(e.vault.as_path()) != root) {
            self.drop_entry(entry, LEFT_WAITING);
        }
    }

    /// The account was removed: what waits for it goes.
    pub(super) fn drop_waiting_of_account(&mut self, id: &str, account: &str) {
        for entry in self.queue.take_where(|e| e.addon == id && e.account == account) {
            self.drop_entry(entry, "the retention did not begin: the account was removed");
        }
    }
}
