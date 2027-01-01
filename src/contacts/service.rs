//! The matching of the contacts of an add-on's address books with the own address books as a host service (EXT-115, ZAM-063 to ZAM-065,
//! #1017). It runs on the computer that syncs the vault, only for started add-ons that have an address-book family (EXT-114), and
//! (a) at the end of every run of an account that ended, after that run's writes, and (b) 1 s after a note of an own address book changed
//! (`REMATCH_AFTER`, `own_print`), as a quiet background task (JOB-001) that no run or retention of the add-on overlaps. It reads the notes of
//! the family by the family's identity keys below its folder, only reads the own notes (ZAM-067) and writes the keys of the matching on the
//! contact note (`engine::run`). The add-on is told nothing and knows no own note.
//!
//! [`Matching`] is the state the window keeps and [`Matching::tick`] its every-frame step. What the add-ons are (which families, where, whether a
//! run or a retention of theirs is going) is said by the caller in [`Candidate`]s (`extension/app/matching.rs`), so nothing here knows an add-on.

use super::engine::{self, OwnBook};
use crate::busy::{Busy, Job, Key};
use crate::chat::Waker;
use crate::extension::app::page::name_of;
use crate::extension::app::scheduler::{Done, Outcome};
use crate::git::TreeLock;
use crate::vault::{FailedTexts, Vault};
use crate::vault_state::VaultSettings;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// How long the notes of the own address books must stay as they are before the contacts are matched with them again (ZAM-065, EXT-115).
pub const REMATCH_AFTER: Duration = Duration::from_secs(1);

/// The task of the matching of one add-on's families.
const MATCH: Key = Key::new("contacts-match");

/// How often the window looks at a running matching.
const POLL: Duration = Duration::from_millis(200);

/// An address-book family of an add-on, as the matching reads it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Family {
    /// The family's name (EXT-111), for the messages.
    pub family: String,
    /// Its folder, vault-relative, checked on the resolved path (ADDON-006); the refusal in words when the check failed: the family is not
    /// matched and the person is told.
    pub folder: Result<PathBuf, String>,
    /// The identity keys of the family: a note has all of them or is no contact of it (EXT-111).
    pub identity: Vec<String>,
}

/// A started add-on that has address-book families, as the window sees it this frame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Candidate {
    pub addon: String,
    pub families: Vec<Family>,
    /// This computer syncs the add-on in the open vault (EXT-105): the other computers never write its notes (ZAM-044).
    pub here: bool,
    /// No run and no retention of the add-on is going and the notes it proposed are written (EXT-112, EXT-102): the matching and the add-on's
    /// writes never overlap.
    pub idle: bool,
}

/// What a finished matching found.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Report {
    /// How many contact notes got other keys of the matching.
    pub changed: u32,
    /// What went wrong, in words (a toast tells the first).
    pub errors: Vec<String>,
}

/// What the window does after a step.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Tick {
    /// Messages for the person: an error of a matching, once per matching.
    pub toasts: Vec<String>,
    /// A matching wrote contact notes: the index reads them again.
    pub changed: bool,
    /// Look again after this long (a change that has to settle, a matching that runs).
    pub repaint_after: Option<Duration>,
}

/// A number for the text of the notes in the folders of the own address books: it changes when one of them is made, changed, moved or
/// removed, and not with any other note.
pub fn own_print(v: &Vault, folders: &[String]) -> u64 {
    use std::hash::{Hash, Hasher};
    let prefixes: Vec<String> = folders.iter().map(|f| format!("{}/", f.to_lowercase())).collect();
    let hash = |x: &dyn Fn(&mut std::collections::hash_map::DefaultHasher)| {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        x(&mut h);
        h.finish()
    };
    // the sum does not depend on the order of the notes
    let mut sum = hash(&|h| prefixes.hash(h));
    for (p, n) in &v.notes {
        if prefixes.iter().any(|x| crate::vault::rel_to_string(p).to_lowercase().starts_with(x)) {
            sum = sum.wrapping_add(hash(&|h| (p, &n.text).hash(h)));
        }
    }
    sum
}

/// The matching of every family of one add-on with the own books, on disk: what the task does. A note whose text is among the `failed` texts of the
/// vault is not written (DATA-034).
fn work(tree: &crate::git::TreeGuard, root: &Path, books: &[OwnBook], families: &[Family], failed: &FailedTexts) -> Report {
    let own = engine::read_own(root, books);
    let mut report = Report::default();
    for f in families {
        match &f.folder {
            Err(why) => report.errors.push(why.clone()),
            Ok(folder) => match engine::run(tree, root, &own, &engine::family_notes(root, folder, &f.identity), failed) {
                Ok(n) => report.changed += n,
                Err((n, why)) => {
                    report.changed += n;
                    report.errors.push(why);
                }
            },
        }
    }
    report
}

/// What the window keeps of the matching (EXT-115).
pub struct Matching {
    /// the vault (`Vault::uid`) the rest is about
    vault: Option<u64>,
    /// the `generation` of the vault's index when last seen
    generation: u64,
    /// the index changed at this time and nobody looked at the own notes since (the change must settle first)
    since: Option<Instant>,
    /// what the own notes were when the matching last ran for them
    seen: Option<u64>,
    /// the add-ons whose run ended and whose contacts are not matched yet
    due: BTreeSet<String>,
    /// the matchings that run, by add-on
    jobs: BTreeMap<String, Job<Report>>,
    /// The window's lock on the vault's files (SYNC-013): a matching writes notes of the add-on, so it runs inside a hold of it (#1389, #1377).
    tree: TreeLock,
    /// The source folders are being moved, or Shale has not been told yet that it may move them (ADDON-020, ADDON-028): no matching starts, the due
    /// ones wait in `due` and run when it is over (#1389).
    paused: bool,
}

impl Default for Matching {
    fn default() -> Self {
        Matching { vault: None, generation: 0, since: None, seen: None, due: BTreeSet::new(), jobs: BTreeMap::new(), tree: TreeLock::unbound(), paused: false }
    }
}

impl Matching {
    /// Every frame: while `paused` no matching starts (a matching writes notes of the add-on); what is due waits and runs afterwards (#1389).
    pub fn set_paused(&mut self, paused: bool) {
        self.paused = paused;
    }

    /// The window's lock on the vault's files, which a matching holds while it writes.
    pub fn set_tree(&mut self, tree: TreeLock) {
        self.tree = tree;
    }

    /// The runs that ended (EXT-105): the contacts of the add-on of each one that ended **well** (`more` false, not cancelled, no error, not waiting for
    /// a yes) are matched when its writes are in; a run that was cancelled, failed or asks is not followed (EXT-115 a).
    pub fn runs_ended(&mut self, done: &[Done]) {
        for d in done.iter().filter(|d| d.outcome == Outcome::Done) {
            self.due.insert(d.addon.clone());
        }
    }

    /// The matching of `addon` runs: its runs and retentions wait for it (EXT-115).
    pub fn running(&self, addon: &str) -> bool {
        self.jobs.contains_key(addon)
    }

    /// Whether anything is going or waits (a test that settles the window waits for it, DEV-041).
    #[cfg(test)]
    pub fn busy(&self) -> bool {
        !self.jobs.is_empty() || !self.due.is_empty() || self.since.is_some()
    }

    /// Every frame: takes in the matchings that ended and starts the ones that are due, for the `candidates` (the started add-ons with address-book
    /// families) of the open `vault` (none: nothing runs), as the vault's `settings` name the own books.
    pub fn tick(&mut self, vault: Option<&Vault>, settings: &VaultSettings, busy: &Busy, waker: &Waker, candidates: &[Candidate]) -> Tick {
        let mut tick = Tick::default();
        self.take_in(&mut tick);
        let Some(vault) = vault else {
            self.vault = None;
            self.since = None;
            return tick;
        };
        if self.vault != Some(vault.uid) {
            *self = Matching { vault: Some(vault.uid), jobs: std::mem::take(&mut self.jobs), due: std::mem::take(&mut self.due), tree: self.tree.clone(), paused: self.paused, ..Matching::default() };
        }
        // an add-on that is no candidate (switched off, none of its families, another computer syncs it) is not matched
        self.due.retain(|a| candidates.iter().any(|c| c.addon == *a && c.here));
        let here: Vec<&Candidate> = candidates.iter().filter(|c| c.here).collect();
        if here.is_empty() {
            self.since = None;
            return tick;
        }
        let books = engine::own_books(settings);
        let follow = self.follow_own_notes(vault, &books, &here, &mut tick);
        for c in here {
            if self.jobs.contains_key(&c.addon) {
                // a change that settled while the matching runs is not lost: it may have read the notes before, so it runs again when it ended
                if follow {
                    self.due.insert(c.addon.clone());
                }
                continue;
            }
            if !c.idle || !(follow || self.due.contains(&c.addon)) {
                continue;
            }
            // nothing is written while the move of the source folders is unanswered or runs; the wish is kept (#1389)
            if self.paused {
                self.due.insert(c.addon.clone());
                continue;
            }
            let (root, books, families, w, tree, failed) = (vault.root.clone(), books.clone(), c.families.clone(), waker.clone(), self.tree.clone(), vault.failed_texts());
            let label = format!("Matching the {} contacts with your address book…", name_of(&c.addon));
            if let Some(job) = busy.spawn_quiet(
                MATCH.with(&c.addon),
                label,
                move || {
                    // (the matching writes notes: it waits for a sync or a save to end and holds the lock while it works)
                    let tree = tree.hold();
                    work(&tree, &root, &books, &families, &failed)
                },
                move || w(),
            ) {
                self.due.remove(&c.addon);
                self.jobs.insert(c.addon.clone(), job);
            }
        }
        if !self.jobs.is_empty() {
            tick.repaint_after = Some(POLL);
        }
        tick
    }

    /// The matchings that ended: the first error of each is a message, and a change is reported.
    fn take_in(&mut self, tick: &mut Tick) {
        for addon in self.jobs.keys().cloned().collect::<Vec<_>>() {
            let result = match self.jobs.get(&addon).map(Job::try_recv) {
                Some(Err(std::sync::mpsc::TryRecvError::Empty)) | None => continue,
                Some(Ok(r)) => r,
                Some(Err(std::sync::mpsc::TryRecvError::Disconnected)) => Err("it stopped without a result".to_string()),
            };
            self.jobs.remove(&addon);
            let name = name_of(&addon);
            match result {
                Ok(report) => {
                    tick.changed |= report.changed > 0;
                    if let Some(e) = report.errors.first() {
                        tick.toasts.push(format!("{name}: the matching with your address book: {e}"));
                    }
                }
                Err(panic) => tick.toasts.push(format!("The matching of the {name} contacts stopped: {panic}")),
            }
        }
    }

    /// Whether a note of an own address book changed and the change stayed for [`REMATCH_AFTER`] (EXT-115 b). A run or a retention that is going
    /// is not followed (it matches itself at its end); the change must settle first, so that typing in a note matches once.
    fn follow_own_notes(&mut self, vault: &Vault, books: &[OwnBook], here: &[&Candidate], tick: &mut Tick) -> bool {
        if here.iter().any(|c| !c.idle) {
            self.since = None;
            return false;
        }
        if self.generation != vault.generation {
            self.generation = vault.generation;
            self.since = Some(Instant::now());
        }
        let Some(since) = self.since else { return false };
        if since.elapsed() < REMATCH_AFTER {
            tick.repaint_after = Some(REMATCH_AFTER);
            return false;
        }
        self.since = None;
        let folders: Vec<String> = books.iter().map(|b| b.folder.clone()).collect();
        let print = own_print(vault, &folders);
        self.seen.replace(print) != Some(print)
    }
}

#[cfg(test)]
#[path = "service_tests.rs"]
mod tests;
