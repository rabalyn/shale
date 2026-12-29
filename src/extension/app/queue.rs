//! What waits for the add-on to be free (EXT-412, #1514): an add-on built on the SDK does one request at a time, so the host runs the syncs and the
//! retentions of one add-on one after the other. Something that is asked for while the add-on has a run or a retention going (or others waiting before it)
//! is put in [`Waiting`], in the order of asking, and starts when the add-on is free ([`AddonsApp::schedule`](super::AddonsApp::schedule), `queue_run.rs`).
//!
//! An entry is an intent, not a request: the account's record, the time zone, the horizon, the proposals that wait, the requester and above all the binding
//! of the services to the vault are taken only when it really starts, by the code that starts what did not wait (EXT-410, EXT-411). This module
//! knows no add-on, no services and no clock: it is a list with the questions the window asks of it, and the answers of what could not start. The setting of a
//! retention is no part of its entry either: its months and its action are read from [`Retentions`] when its turn comes.

use super::scheduler::{Done, PruneDone};
use shale_source_protocol::PruneAction;
use std::collections::BTreeMap;
use std::path::PathBuf;

/// What a retention that waited says when the vault it was asked for was left before it began (EXT-412): it retired nothing.
pub const LEFT_WAITING: &str = "the retention did not begin because another vault was opened (or this one was closed): nothing was retired, the next cleanup goes on";

/// What a retention that waited says when its setting was switched off, or waits for the person's yes again, before its turn came (EXT-412): it retired nothing.
pub const RETENTION_OFF: &str = "the retention did not begin because it was switched off or waits for your yes again: nothing was retired, the next cleanup goes on when it is on";

/// The retentions that are on now (EXT-412): for each add-on and cache (in this order) the months and the action of the setting of the frame. Only a retention that is
/// switched on and that the person said yes to is in it.
pub type Retentions = BTreeMap<(String, String), (u32, PruneAction)>;

/// What an entry is for.
#[derive(Clone, Debug, PartialEq)]
pub enum Work {
    /// A sync of the account: after the person's yes (`confirmed`) and by hand (`manual`), both as the run says them (EXT-105, ZAM-059).
    Sync { confirmed: bool, manual: bool },
    /// The retention of the account's notes in the cache `cache` (EXT-102). It carries no months and no action: they are read from the setting when its turn
    /// comes ([`Retentions`], EXT-412).
    Retention { cache: String },
}

/// One thing that waits.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub addon: String,
    pub account: String,
    /// The vault it was asked for: it starts there or not at all.
    pub vault: PathBuf,
    pub work: Work,
}

impl Entry {
    fn is_sync_of(&self, addon: &str, account: &str) -> bool {
        self.addon == addon && self.account == account && matches!(self.work, Work::Sync { .. })
    }
}

/// The entries that wait, in the order they were asked for, and the answers of the ones that did not start, which the window takes in with the answers of the
/// runs and retentions that did (`poll_syncs`, `poll_prunes`).
#[derive(Default)]
pub struct Waiting {
    entries: Vec<Entry>,
    /// A sync the person asked for that could not start.
    failed_syncs: Vec<Done>,
    /// A retention that did not begin, with the words.
    failed_prunes: Vec<PruneDone>,
}

impl Waiting {
    /// Puts `entry` last.
    pub fn push(&mut self, entry: Entry) {
        self.entries.push(entry);
    }

    /// Nothing waits.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Something of add-on `addon` waits.
    pub fn has_any(&self, addon: &str) -> bool {
        self.entries.iter().any(|e| e.addon == addon)
    }

    /// The ids of the add-ons that have something waiting, each once, in the order of their first entry.
    pub fn addons(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for e in &self.entries {
            if !out.contains(&e.addon) {
                out.push(e.addon.clone());
            }
        }
        out
    }

    /// A sync of the account waits.
    pub fn has_sync(&self, addon: &str, account: &str) -> bool {
        self.entries.iter().any(|e| e.is_sync_of(addon, account))
    }

    /// A retention of the account's notes in `cache` waits.
    pub fn has_retention(&self, addon: &str, account: &str, cache: &str) -> bool {
        self.entries.iter().any(|e| e.addon == addon && e.account == account && matches!(&e.work, Work::Retention { cache: c } if c == cache))
    }

    /// Asks again for the sync of the account that waits for `vault`: what it is for adds up (`confirmed` and `manual` stay when they were set). Whether there
    /// was such an entry; if not, nothing changed.
    pub fn merge_sync(&mut self, addon: &str, account: &str, vault: &std::path::Path, (confirmed, manual): (bool, bool)) -> bool {
        for e in &mut self.entries {
            if let (true, Work::Sync { confirmed: c, manual: m }) = (e.is_sync_of(addon, account) && e.vault == vault, &mut e.work) {
                *c |= confirmed;
                *m |= manual;
                return true;
            }
        }
        false
    }

    /// Takes the first entry of add-on `addon` (the one asked for first) out of the list.
    pub fn take_first(&mut self, addon: &str) -> Option<Entry> {
        let at = self.entries.iter().position(|e| e.addon == addon)?;
        Some(self.entries.remove(at))
    }

    /// Takes every entry for which `gone` is true out of the list, in their order.
    pub fn take_where(&mut self, gone: impl Fn(&Entry) -> bool) -> Vec<Entry> {
        let (out, keep): (Vec<Entry>, Vec<Entry>) = std::mem::take(&mut self.entries).into_iter().partition(|e| gone(e));
        self.entries = keep;
        out
    }

    /// A sync that the person asked for did not start: the window tells it (`poll_syncs`).
    pub fn answer_sync(&mut self, done: Done) {
        self.failed_syncs.push(done);
    }

    /// A retention did not begin: the job of the data usage that counts its accounts is answered with the words (`poll_prunes`).
    pub fn answer_prune(&mut self, done: PruneDone) {
        self.failed_prunes.push(done);
    }

    /// The answers of the syncs that did not start, once.
    pub fn take_sync_answers(&mut self) -> Vec<Done> {
        std::mem::take(&mut self.failed_syncs)
    }

    /// The answers of the retentions that did not begin, once.
    pub fn take_prune_answers(&mut self) -> Vec<PruneDone> {
        std::mem::take(&mut self.failed_prunes)
    }

    /// An answer waits to be taken in.
    pub fn has_answers(&self) -> bool {
        !self.failed_syncs.is_empty() || !self.failed_prunes.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::extension::app::scheduler::Outcome;
    use std::path::Path;

    fn sync(addon: &str, account: &str, vault: &str, confirmed: bool, manual: bool) -> Entry {
        Entry { addon: addon.into(), account: account.into(), vault: PathBuf::from(vault), work: Work::Sync { confirmed, manual } }
    }

    fn retention(addon: &str, account: &str, cache: &str) -> Entry {
        Entry { addon: addon.into(), account: account.into(), vault: PathBuf::from("v"), work: Work::Retention { cache: cache.into() } }
    }

    // spec: EXT-412
    #[test]
    fn ext_412_the_first_entry_of_an_add_on_is_the_one_asked_for_first_and_the_others_keep_their_place() {
        let mut w = Waiting::default();
        assert!(w.is_empty() && !w.has_any("a") && w.take_first("a").is_none());
        w.push(sync("a", "one", "v", false, false));
        w.push(sync("b", "x", "v", false, false));
        w.push(retention("a", "two", "c"));
        w.push(sync("a", "three", "v", false, false));
        assert_eq!(w.addons(), ["a", "b"], "each add-on once, in the order of its first entry");
        assert!(w.has_any("a") && w.has_any("b") && !w.has_any("c"));
        assert_eq!(w.take_first("a").unwrap().account, "one");
        assert_eq!(w.take_first("a").unwrap().account, "two", "a retention takes its place in the line like a sync");
        assert_eq!(w.take_first("a").unwrap().account, "three");
        assert!(w.take_first("a").is_none() && w.has_any("b"), "the entry of the other add-on was not touched");
    }

    // spec: EXT-412
    #[test]
    fn ext_412_a_second_ask_for_a_sync_that_waits_adds_up_what_it_is_for_and_one_for_another_vault_or_account_does_not() {
        let mut w = Waiting::default();
        w.push(sync("a", "one", "v", false, false));
        assert!(w.has_sync("a", "one") && !w.has_sync("a", "two") && !w.has_sync("b", "one"));
        assert!(!w.merge_sync("a", "one", Path::new("other"), (true, true)), "another vault is another entry");
        assert!(!w.merge_sync("a", "two", Path::new("v"), (true, true)));
        assert!(w.merge_sync("a", "one", Path::new("v"), (true, false)));
        assert!(w.merge_sync("a", "one", Path::new("v"), (false, true)));
        assert!(w.merge_sync("a", "one", Path::new("v"), (false, false)), "nothing that was set is taken back");
        assert_eq!(w.take_first("a").unwrap().work, Work::Sync { confirmed: true, manual: true });
        assert!(w.is_empty());
    }

    // spec: EXT-412
    #[test]
    fn ext_412_a_retention_is_told_from_a_sync_and_from_a_retention_of_another_cache() {
        let mut w = Waiting::default();
        w.push(retention("a", "one", "c1"));
        assert!(w.has_retention("a", "one", "c1") && !w.has_retention("a", "one", "c2") && !w.has_retention("a", "two", "c1"));
        assert!(!w.has_sync("a", "one"), "a retention is no sync of its account");
        assert!(!w.merge_sync("a", "one", Path::new("v"), (true, true)), "and a sync does not merge into it");
        w.push(sync("a", "one", "v", false, false));
        assert!(w.has_sync("a", "one"));
    }

    // spec: EXT-412
    #[test]
    fn ext_412_what_a_condition_names_is_taken_out_in_its_order_and_the_rest_stays() {
        let mut w = Waiting::default();
        w.push(sync("a", "one", "v1", false, false));
        w.push(sync("a", "two", "v2", false, false));
        w.push(retention("a", "three", "c"));
        let gone = w.take_where(|e| e.vault != Path::new("v1"));
        assert_eq!(gone.iter().map(|e| e.account.as_str()).collect::<Vec<_>>(), ["two", "three"]);
        assert_eq!(w.take_first("a").unwrap().account, "one");
        assert!(w.is_empty() && w.take_where(|_| true).is_empty());
    }

    // spec: EXT-412
    #[test]
    fn ext_412_the_answers_of_what_did_not_start_are_taken_once() {
        let mut w = Waiting::default();
        assert!(!w.has_answers());
        w.answer_sync(Done { addon: "a".into(), account: "one".into(), outcome: Outcome::Failed("no".into()), counts: None });
        w.answer_prune(PruneDone { addon: "a".into(), cache: "c".into(), account: "one".into(), result: Err("words".into()) });
        assert!(w.has_answers());
        assert_eq!(w.take_sync_answers().len(), 1);
        assert!(w.has_answers(), "the retention's answer is still there");
        assert_eq!(w.take_prune_answers()[0].result, Err("words".to_string()));
        assert!(!w.has_answers() && w.take_sync_answers().is_empty() && w.take_prune_answers().is_empty());
    }
}
